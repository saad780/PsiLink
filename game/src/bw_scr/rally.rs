//! Local controls for opt-in private lobbies. Never put a raw unit pointer in retained state.
//! Each order is issued through the game's normal local selection and command path.
mod larva;
mod mining;
mod plan;
mod production;
mod workers;
use self::plan::*;
use super::draw_overlay::{BwVars, GROUP_DOUBLE_PRESS, MapView, player_portrait};
use super::split_hud::{self, Layout};
use crate::bw::{self, Bw, commands::id};
use bw_dat::{Unit, UnitArray, unit};
use egui::{Color32, Modifiers, Pos2, Rect, pos2};
use overlay_ui::observer::{SelectedUnitClick, render_player_selection};
use parking_lot::Mutex;
use std::time::{Duration, Instant};

pub(super) use larva::select_larva;
pub(super) use production::production_ran;

#[derive(Default)]
struct Selection {
    tags: Vec<u32>,
    player: u8,
    buildings: bool,
    recalled: bool,
    enabled: u32,
    production: production::Production,
}

// The engine also clamps zoom inside update_game_screen_size. Limit the override to the
// one synchronous resize of an opted-in player's HD camera, on the calling thread. All other
// requests (including native wheel animations, observers and replays) keep the native result.
thread_local! {
    static CAMERA_REQUEST: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

pub(super) fn camera_scale(requested: f32, native: f32) -> f32 {
    CAMERA_REQUEST
        .get()
        .filter(|&target| {
            (1.0 / MAX_VIEW_WIDTH..1.0).contains(&target) && (requested - target).abs() < 0.0001
        })
        .unwrap_or(native)
}

pub(super) fn resize_at_zoom(scale: f32, resize: impl FnOnce()) {
    let previous = CAMERA_REQUEST.replace(Some(scale));
    resize();
    CAMERA_REQUEST.set(previous);
}

#[cfg(test)]
#[test]
fn only_the_pending_local_camera_request_can_extend_zoom() {
    assert_eq!(camera_scale(0.8, 1.0), 1.0);
    CAMERA_REQUEST.set(Some(0.8));
    assert_eq!(camera_scale(0.8, 1.0), 0.8);
    assert_eq!(camera_scale(0.9, 1.0), 1.0);
    CAMERA_REQUEST.set(Some(0.5));
    assert_eq!(camera_scale(0.5, 1.0), 0.5);
    CAMERA_REQUEST.set(Some(0.49));
    assert_eq!(camera_scale(0.49, 1.0), 1.0);
    CAMERA_REQUEST.set(None);
    assert_eq!(camera_scale(0.8, 1.0), 1.0);
}

static ACTIVE: Mutex<Option<Selection>> = Mutex::new(None);

/// Whether F2 selects the army and whether F3 cycles idle workers, as the player last left each.
/// Both are SC:R's own keys for jumping to a saved view, so they stay the game's until the player
/// gives them to these controls.
static KEY_PREFS: Mutex<(bool, bool)> = Mutex::new((false, false));

/// Reads the player's saved choice of keys from the app's local settings, which arrive before the
/// game starts. Missing values keep the keys with the game.
pub(super) fn load_key_prefs(local: &serde_json::Map<String, serde_json::Value>) {
    let key = |name: &str| local.get(name).and_then(|v| v.as_bool());
    let mut prefs = KEY_PREFS.lock();
    if let Some(on) = key("selectArmyKeyOn") {
        prefs.0 = on;
    }
    if let Some(on) = key("idleWorkerKeyOn") {
        prefs.1 = on;
    }
}

/// Changes the player's choice of keys, `(F2, F3)`, and keeps it for the games after this one.
fn save_key_prefs(change: impl FnOnce(&mut (bool, bool))) {
    let (army, idle) = {
        let mut prefs = KEY_PREFS.lock();
        let before = *prefs;
        change(&mut prefs);
        if *prefs == before {
            return;
        }
        *prefs
    };
    let mut saved = crate::app_messages::SettingsChanged::default();
    saved.local.insert("selectArmyKeyOn".into(), army.into());
    saved.local.insert("idleWorkerKeyOn".into(), idle.into());
    crate::game_thread::send_game_msg_to_async(
        crate::game_thread::GameThreadMessage::SettingsChanged(saved),
    );
}

/// The controls a game starts with on: all the lobby allows, less the army's key while the player
/// keeps F2 for the game.
fn starting_controls(allowed: u32, army_key: bool) -> u32 {
    if army_key { allowed } else { allowed & !ARMY }
}

fn available(unit: Unit, player: u8) -> bool {
    unit.player() == player
        && !unit.is_dying()
        && !unit.is_hidden()
        // Ammunition in flight is on the active list alongside the units that launched it.
        && !matches!(unit.id(), unit::INTERCEPTOR | unit::SCARAB | unit::NUCLEAR_MISSILE)
        && !unit.id().is_subunit()
        && (unit.id().is_building() || unsafe { super::can_be_group_selected(*unit) })
}

fn resolve(array: UnitArray, tag: u32, player: u8) -> Option<Unit> {
    array
        .get_by_unique_id(tag)
        .filter(|&u| available(u, player))
}

impl Selection {
    fn primary_size(&self) -> usize {
        if self.buildings { 1 } else { 12 }
    }

    /// Install a nonempty, validated selection. Sending the primary batch calls back into
    /// `expand`, so release the lock first and store any extra units after the send.
    fn install(self, array: UnitArray) {
        let n = self.tags.len().min(self.primary_size());
        let primary: Vec<_> = self.tags[..n]
            .iter()
            .filter_map(|&t| resolve(array, t, self.player))
            .map(|u| *u)
            .collect();
        let game = bw::get_bw();
        let command = select(&self.tags[..n]);
        *ACTIVE.lock() = None;
        unsafe {
            // A player's selection must be tracked through rollback, even when a hotkey
            // or an extended drag made it. Send the full primary batch on the wire.
            (game.selection.select_units)(primary.len(), primary.as_ptr(), 0, 0);
            (game.send_command)(command.as_ptr(), command.len());
        }
        if self.tags.len() > n || (self.recalled && !self.buildings) {
            *ACTIVE.lock() = Some(self);
        }
    }
}

/// Only the primary selection is in the game's twelve slots. The renderer supplies
/// visuals for the other members without attaching images to simulation sprites.
pub(super) fn additional_selection(array: Option<UnitArray>, player: u8) -> Vec<Unit> {
    let active = ACTIVE.lock();
    let (Some(selection), Some(array)) = (active.as_ref(), array) else {
        return Vec::new();
    };
    if selection.player != player {
        return Vec::new();
    }
    selection
        .tags
        .iter()
        .skip(selection.primary_size())
        .filter_map(|&tag| resolve(array, tag, player))
        .collect()
}

// Called on the game thread, before the command is put in the outgoing turn. The caller
// forwards returned packets directly so synthetic selects cannot recurse through this hook.
pub(super) fn expand(command: &[u8]) -> Option<Vec<Vec<u8>>> {
    let &op = command.first()?;
    if mining::sending() {
        return None;
    }
    let mut active = ACTIVE.lock();
    mining::manual_order(op, active.as_ref());
    let selection = active.as_mut()?;
    match op {
        id::SELECT
        | id::SELECT_EXTENDED
        | id::SELECT_ADD
        | id::SELECT_ADD_EXTENDED
        | id::SELECT_REMOVE
        | id::SELECT_REMOVE_EXTENDED
        | id::LEAVE_GAME => {
            *active = None;
            return None;
        }
        id::HOTKEY if command.get(1) == Some(&1) => {
            *active = None;
            return None;
        }
        id::TRAIN | id::RESEARCH | id::UPGRADE => {
            return selection.distribute(unsafe { bw::get_bw().unit_array()? }, command);
        }
        id::RIGHT_CLICK
        | id::RIGHT_CLICK_EXTENDED
        | id::TARGETED_ORDER
        | id::TARGETED_ORDER_EXTENDED
        | id::UNIT_MORPH
        | 0x1a
        | 0x1b
        | 0x1c
        | 0x2b => (),
        _ => return None,
    }
    let game = bw::get_bw();
    let array = unsafe { game.unit_array()? };
    let simulated = unsafe { game.rollback_simulated_selection() };
    selection_orders(
        selection,
        array,
        command,
        simulated.iter().map(|u| u.unit()),
    )
}

fn selection_orders(
    selection: &Selection,
    array: UnitArray,
    command: &[u8],
    simulated: impl Iterator<Item = *mut bw::Unit>,
) -> Option<Vec<Vec<u8>>> {
    let op = *command.first()?;
    if selection.buildings {
        resolve(array, *selection.tags.first()?, selection.player)?;
    }
    let units = selection.tags.iter().copied().filter_map(|tag| {
        let u = resolve(array, tag, selection.player)?;
        (u.id().is_building() == selection.buildings).then_some((tag, u))
    });
    // Hydralisks and Mutalisks share this command. Only expand all-larva groups.
    let tags: Vec<_> = units
        .map(|(tag, u)| (op != id::UNIT_MORPH || u.id() == unit::LARVA).then_some(tag))
        .collect::<Option<_>>()?;
    // Selection circles update before the simulation. Only resend the primary batch
    // when it differs, so repeated clicks on a synchronized group cost one order each.
    let reselect = !selection.buildings
        && !tags
            .iter()
            .take(12)
            .filter_map(|&tag| array.get_by_unique_id(tag).map(|u| *u))
            .eq(simulated);
    Some(batches(&tags, selection.buildings, reselect, command))
}

/// An upgrade can change the available commands without changing which bases are
/// selected together. Keep the real unit IDs for the command card and production.
fn selection_kind(id: bw_dat::UnitId) -> bw_dat::UnitId {
    match id {
        unit::LAIR | unit::HIVE => unit::HATCHERY,
        _ => id,
    }
}

pub(super) struct BuildingClicks {
    pub(super) is_selecting: super::Value<u8>,
    pub(super) find_unit_for_click: unsafe extern "C" fn(u32, u32) -> *mut bw::Unit,
}

/// The window receives the release before SC:R finishes its selection. Save the primary
/// building even when it is the only one, since only groups have an entry in ACTIVE.
fn shift_building_click(map: Pos2, mut saved: Vec<u32>) -> Option<Action> {
    let game = bw::get_bw();
    let clicks = game.building_clicks.as_ref()?;
    unsafe {
        // Only a map selection starts this drag. Rally targets, placement and console clicks
        // never do. Use SC:R's hit test so a unit on top of a building wins the same click.
        if clicks.is_selecting.resolve() == 0
            || !(0.0..game.map_width_pixels.resolve() as f32).contains(&map.x)
            || !(0.0..game.map_height_pixels.resolve() as f32).contains(&map.y)
        {
            return None;
        }
        let player = game.local_unique_player_id.resolve() as u8;
        let primary = game.client_selection()[0]?;
        if !primary.id().is_building() || !available(primary, player) {
            return None;
        }
        let array = game.unit_array()?;
        let first = array.to_unique_id(primary);
        if saved.is_empty() {
            saved.push(first);
        } else if saved[0] != first {
            return None;
        }
        let hit = Unit::from_ptr((clicks.find_unit_for_click)(map.x as u32, map.y as u32))?;
        if !hit.id().is_building() || !available(hit, player) {
            return None;
        }
        Some(Action::ToggleBuilding(saved, array.to_unique_id(hit)))
    }
}

/// Recheck every member after native input. A mixed drag selection has no single type to
/// extend. Removing the primary promotes the next building without reordering the others.
fn toggle_building(
    mut tags: Vec<u32>,
    clicked: u32,
    cap: usize,
    building: impl Fn(u32) -> Option<bw_dat::UnitId>,
) -> Option<Vec<u32>> {
    let kind = selection_kind(building(clicked)?);
    if tags.is_empty()
        || tags
            .iter()
            .any(|&tag| building(tag).map(selection_kind) != Some(kind))
    {
        return None;
    }
    if let Some(index) = tags.iter().position(|&tag| tag == clicked) {
        if tags.len() == 1 {
            return None;
        }
        tags.remove(index);
    } else if tags.len() < cap {
        tags.push(clicked);
    }
    Some(tags)
}

struct BuildingClick {
    tag: u32,
    pos: Pos2,
    time: Instant,
}

impl BuildingClick {
    fn follows(&self, first: &Self, interval: Duration) -> bool {
        self.tag == first.tag
            && self.pos.distance(first.pos) <= 5.0
            && self.time.duration_since(first.time) <= interval
    }
}

#[cfg(test)]
mod building_click_tests {
    use super::*;

    #[test]
    fn shift_click_toggles_one_base_and_keeps_selection_order() {
        let bases = [unit::HIVE, unit::HATCHERY, unit::LAIR, unit::HIVE];
        let click = |tags, target| {
            toggle_building(tags, target, 12, |tag| bases.get(tag as usize - 1).copied())
        };
        let pair = click(vec![1], 4).unwrap();
        assert_eq!(pair, [1, 4]);
        let group = click(click(pair, 2).unwrap(), 3).unwrap();
        assert_eq!(group, [1, 4, 2, 3]);
        let group = click(group, 4).unwrap();
        assert_eq!(group, [1, 2, 3]);
        let group = click(group, 1).unwrap();
        assert_eq!(group, [2, 3]);
        assert_eq!(click(group, 3).unwrap(), [2]);
        assert!(click(vec![2], 2).is_none());
    }

    #[test]
    fn shift_click_needs_a_live_matching_group_and_respects_the_cap() {
        let building = |tag| match tag {
            1..=49 => Some(unit::GATEWAY),
            50 => Some(unit::NEXUS),
            _ => None,
        };
        for cap in [12, 24, 48] {
            let full: Vec<_> = (1..=cap as u32).collect();
            assert_eq!(
                toggle_building(full.clone(), 49, cap, building).unwrap(),
                full
            );
            let shorter = toggle_building(full, 1, cap, building).unwrap();
            assert_eq!(shorter.len(), cap - 1);
            let added = toggle_building(shorter, 49, cap, building).unwrap();
            assert_eq!(added.len(), cap);
            assert_eq!(added[0], 2);
            assert_eq!(added[cap - 1], 49);
        }
        for (tags, target) in [
            (vec![], 1),
            (vec![1], 50),
            (vec![1, 50], 2),
            (vec![1, 51], 2),
            (vec![1, 2], 51),
        ] {
            assert!(toggle_building(tags, target, 12, building).is_none());
        }
    }

    #[test]
    fn other_shift_gestures_keep_their_native_or_box_behavior() {
        let pos = pos2(120.0, 100.0);
        let mut controls = Controls {
            can_use_keys: true,
            projection: Some(Projection {
                view: MapView {
                    left: 0,
                    top: 0,
                    width: 853,
                    height: 480,
                },
                width: 1600.0,
                wide: true,
            }),
            ..Default::default()
        };
        for (enabled, modifiers) in [
            (0, Modifiers::SHIFT),
            (LIMIT, Modifiers::SHIFT),
            (BUILDINGS, Modifiers::SHIFT | Modifiers::CTRL),
            (BUILDINGS, Modifiers::SHIFT | Modifiers::ALT),
        ] {
            controls.enabled = enabled;
            controls.pointer(pos, true, modifiers);
            controls.pointer(pos, false, modifiers);
            assert!(controls.pending.is_empty());
        }
        controls.pointer(pos, true, Modifiers::SHIFT);
        controls.cancel_drag();
        controls.pointer(pos, false, Modifiers::SHIFT);
        assert!(controls.pending.is_empty());
        controls.pointer(pos, true, Modifiers::SHIFT);
        controls.pointer(pos2(130.0, 100.0), false, Modifiers::SHIFT);
        assert!(matches!(
            controls.pending.as_slice(),
            [Action::Box(_, true, _)]
        ));
    }

    #[test]
    fn building_clicks_work_independently_of_the_expanded_unit_limit() {
        let pos = pos2(200.0, 100.0);
        for cap in [12, 24, 48] {
            let enabled = controls(VERSION | BUILDINGS | ((cap - 12) << 9));
            let mut controls = Controls {
                enabled,
                can_use_keys: true,
                projection: Some(Projection {
                    view: MapView {
                        left: 0,
                        top: 0,
                        width: 853,
                        height: 480,
                    },
                    width: 1600.0,
                    wide: false,
                }),
                ..Controls::default()
            };
            for _ in 0..2 {
                controls.pointer(pos, true, Modifiers::NONE);
                controls.pointer(pos, false, Modifiers::NONE);
            }
            assert!(matches!(
                controls.pending.as_slice(),
                [Action::SameType(..), Action::SameType(..)]
            ));
            let candidates = (1..=60).map(|tag| (tag, tag == 60));
            let selected = extend_type_selection(&[60], candidates, limit(enabled)).unwrap();
            assert_eq!(selected.len(), cap as usize);
            assert_eq!(selected[0], 60);
            assert!(!selected[1..].contains(&60));
        }
    }

    #[test]
    fn only_a_quick_second_click_on_the_same_building_counts() {
        let interval = Duration::from_millis(400);
        let start = Instant::now();
        let click = |tag, x, ms| BuildingClick {
            tag,
            pos: pos2(x, 100.0),
            time: start + Duration::from_millis(ms),
        };
        let first = click(20, 100.0, 0);
        assert!(click(20, 103.0, 200).follows(&first, interval));
        assert!(!click(21, 100.0, 200).follows(&first, interval));
        assert!(!click(20, 120.0, 200).follows(&first, interval));
        assert!(!click(20, 100.0, 401).follows(&first, interval));
    }

    #[test]
    fn each_zerg_base_selects_all_tiers_with_the_clicked_base_first() {
        let buildings = [
            (1, unit::HATCHERY),
            (2, unit::LAIR),
            (3, unit::HIVE),
            (4, unit::HATCHERY),
            (5, unit::SPAWNING_POOL),
            (6, unit::NEXUS),
            (7, unit::NEXUS),
        ];
        for (clicked, id) in buildings {
            let matches = buildings
                .into_iter()
                .filter(|&(_, other)| selection_kind(other) == selection_kind(id))
                .map(|(tag, _)| (tag, tag == clicked));
            let tags = extend_type_selection(&[clicked], matches, limit(BUILDINGS));
            match clicked {
                1..=4 => {
                    let mut tags = tags.unwrap();
                    assert_eq!(tags[0], clicked);
                    tags.sort_unstable();
                    assert_eq!(tags, [1, 2, 3, 4]);
                }
                5 => assert!(tags.is_none()),
                6 => assert_eq!(tags.unwrap(), [6, 7]),
                7 => assert_eq!(tags.unwrap(), [7, 6]),
                _ => unreachable!(),
            }
        }
    }
}

/// A drag can scroll the view between its endpoints. Project each corner through the
/// camera that displayed it, using the full displayed width even on ultrawide monitors.
#[derive(Clone, Copy)]
struct Projection {
    view: MapView,
    width: f32,
    wide: bool,
}

impl Projection {
    fn map_point(self, pos: Pos2) -> Pos2 {
        let units = self.view.width as f32 / self.width.max(1.0);
        pos2(self.view.left as f32, self.view.top as f32) + pos.to_vec2() * units
    }
}

struct DragStart {
    screen: Pos2,
    map: Pos2,
    saved: Vec<u32>,
    shift_only: bool,
}

enum Action {
    Portrait(u32, SelectedUnitClick),
    Army,
    Idle,
    Cycle,
    /// A number key: the group, whether Ctrl and Shift were held, and when it was pressed.
    Group(usize, bool, bool, Instant),
    SameType(Pos2, Instant),
    ToggleBuilding(Vec<u32>, u32),
    Box(Rect, bool, Vec<u32>),
}

#[derive(Default)]
pub(super) struct Controls {
    allowed: u32,
    enabled: u32,
    can_use_keys: bool,
    camera: CameraZoom,
    zoom_notice: Option<Instant>,
    projection: Option<Projection>,
    start: Option<DragStart>,
    building_click: Option<BuildingClick>,
    show_controls: bool,
    feedback_requested: bool,
    /// Whether the console is split into scaled-down pieces, their size in percent, and whether
    /// they show the race's own art.
    split: bool,
    console_percent: u8,
    race_art: bool,
    /// Whether F3 cycles idle workers, as their button does. F2's own control is `ARMY`.
    idle_key: bool,
    pending: Vec<Action>,
    groups: [Vec<u32>; 10],
    workers: workers::Workers,
    cycle: Vec<u32>,
    cycle_kind: Option<bw_dat::UnitId>,
    /// The number-key group last recalled and when, so a second press can center on it.
    last_recall: Option<(usize, Instant)>,
    reset: bool,
}

/// Notes a recall of number-key group `group` pressed at `at`, and answers whether it follows a
/// recall of the same group closely enough to center the view on it, as pressing a group's key
/// twice does in the game.
fn recalled_twice(last: &mut Option<(usize, Instant)>, group: usize, at: Instant) -> bool {
    let twice = last.is_some_and(|(previous, then)| {
        previous == group && at.saturating_duration_since(then) < GROUP_DOUBLE_PRESS
    });
    *last = Some((group, at));
    twice
}

impl Controls {
    pub(super) fn key(&mut self, key: i32, m: Modifiers) -> bool {
        if !self.can_use_keys || m.alt {
            return false;
        }
        let action = match key {
            0x30..=0x39 if self.enabled & GROUPS != 0 => {
                Action::Group((key - 0x30) as usize, m.ctrl, m.shift, Instant::now())
            }
            0x71 if self.enabled & ARMY != 0 && !m.ctrl && !m.shift => Action::Army,
            0x72 if self.enabled & IDLE != 0 && self.idle_key && !m.ctrl && !m.shift => {
                Action::Idle
            }
            9 if self.enabled & CYCLE != 0 && !m.ctrl => Action::Cycle,
            _ => return false,
        };
        self.pending.push(action);
        true
    }

    pub(super) fn pointer(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        let Some(projection) = self.projection else {
            return;
        };
        if !self.can_use_keys || (!projection.wide && self.enabled & (LIMIT | BUILDINGS) == 0) {
            return;
        }
        let map = projection.map_point(pos);
        if pressed {
            let saved = ACTIVE
                .lock()
                .as_ref()
                .map(|s| s.tags.clone())
                .unwrap_or_default();
            self.start = Some(DragStart {
                screen: pos,
                map,
                saved,
                shift_only: modifiers == Modifiers::SHIFT,
            });
        } else if let Some(start) = self.start.take() {
            if start.screen.distance(pos) > 5.0 {
                self.pending.push(Action::Box(
                    Rect::from_two_pos(start.map, map),
                    modifiers.shift,
                    start.saved,
                ));
            } else if !modifiers.shift {
                self.pending.push(Action::SameType(pos, Instant::now()));
            } else {
                self.building_click = None;
                if self.enabled & BUILDINGS != 0
                    && start.shift_only
                    && modifiers == Modifiers::SHIFT
                    && let Some(action) = shift_building_click(map, start.saved)
                {
                    self.pending.push(action);
                }
            }
        }
    }

    pub(super) fn cancel_drag(&mut self) {
        self.start = None;
        self.building_click = None;
    }

    pub(super) fn wheel(&mut self, delta: i16) -> bool {
        if !self.can_use_keys || self.enabled & ZOOM == 0 || self.start.is_some() {
            return false;
        }
        self.camera.scroll(delta);
        self.zoom_notice = Some(Instant::now());
        true
    }

    fn zoom(&mut self, bw: &BwVars) {
        let view = bw.map_view;
        let game = bw::get_bw();
        unsafe {
            let Some(target) = self.camera.target(
                self.enabled & ZOOM != 0 && bw.is_hd,
                game.zoom.resolve(),
                (view.width, view.height),
                bw.map_size,
            ) else {
                return;
            };
            // Let the engine update the projection, scroll bounds and coordinate conversion
            // together. Pre-setting zoom can leave the scale changed and the view untouched.
            resize_at_zoom(target, || (game.update_game_screen_size)(target));
            let width = game.game_screen_width_bwpx.resolve();
            let scale = game.zoom.resolve();
            debug!(
                "RallyRoom zoom {target:.3}: view width {} -> {width} map pixels (HD {}, scale {scale:.3}, clamp {})",
                view.width,
                bw.is_hd,
                game.clamp_zoom.is_some(),
            );
            self.zoom_notice = Some(Instant::now());
            if !self.camera.applied(target, scale, width) {
                // Don't leave the mouse converting against a scale the renderer didn't apply.
                (game.update_game_screen_size)(self.camera.normal_scale());
                return;
            }
            game.center_screen(&bw::Point {
                x: (view.left + view.width / 2) as i16,
                y: (view.top + view.height / 2) as i16,
            });
        }
    }

    fn install(&self, tags: &[u32], player: u8, array: UnitArray, recalled: bool) {
        let mut tags: Vec<_> = tags
            .iter()
            .copied()
            .filter(|&tag| resolve(array, tag, player).is_some())
            .collect();
        let Some(first) = tags.first().and_then(|&tag| resolve(array, tag, player)) else {
            return;
        };
        let buildings = first.id().is_building();
        tags.retain(|&t| {
            resolve(array, t, player).is_some_and(|u| u.id().is_building() == buildings)
        });
        tags.truncate(if buildings && self.enabled & BUILDINGS == 0 {
            1
        } else {
            limit(self.enabled)
        });
        Selection {
            tags,
            player,
            buildings,
            recalled,
            enabled: self.enabled,
            ..Selection::default()
        }
        .install(array);
    }

    pub(super) fn step(&mut self, bw: &BwVars, mask: u32, width: f32, accepts_input: bool) {
        let allowed = if bw.game_started && !bw.is_replay_or_obs && bw.local_player_id < 8 {
            controls(mask)
        } else {
            0
        };
        // Classic lobbies can change the local HUD without enabling gameplay shortcuts.
        let show_controls = allowed != 0
            || (mask & !(128 | 256) == VERSION
                && bw.game_started
                && !bw.is_replay_or_obs
                && bw.local_player_id < 8);
        if allowed != self.allowed || show_controls != self.show_controls {
            *ACTIVE.lock() = None;
            let (split, console_percent, race_art) = split_hud::saved_prefs();
            let (army_key, idle_key) = *KEY_PREFS.lock();
            *self = Self {
                allowed,
                show_controls,
                enabled: starting_controls(allowed, army_key),
                split,
                console_percent,
                race_art,
                idle_key,
                ..Default::default()
            };
        }
        mining::step(bw, self.enabled & AUTO_MINE != 0);
        if !show_controls {
            return;
        }
        self.can_use_keys = accepts_input;
        if !accepts_input {
            self.cancel_drag();
            self.pending.clear();
        }
        self.projection = Some(Projection {
            view: bw.map_view,
            width,
            wide: bw.view_height < 1.0,
        });
        self.camera.fit_window(bw.view_height);
        self.zoom(bw);
        let Some(array) = bw.units else {
            return;
        };
        let player = bw.local_player_id;
        if self.enabled & IDLE != 0 {
            self.workers.update(bw, array);
        }
        self.apply_selection(player, array, &bw.client_selection, bw.map_view, width);
    }

    /// BW dispatches orders between draws. Apply earlier mouse releases and group keys in
    /// message order so that even a click in the same frame uses the recalled selection.
    pub(super) fn before_input(&mut self, width: f32) {
        if self.pending.is_empty() || !self.can_use_keys {
            return;
        }
        let game = bw::get_bw();
        unsafe {
            let player = game.local_unique_player_id.resolve() as u8;
            if player < 8
                && let Some(array) = game.unit_array()
            {
                self.apply_selection(
                    player,
                    array,
                    &game.client_selection(),
                    game.map_view(),
                    width,
                );
            }
        }
    }

    fn apply_selection(
        &mut self,
        player: u8,
        array: UnitArray,
        client: &[Option<Unit>; 12],
        view: MapView,
        width: f32,
    ) {
        let mut current: Vec<_> = client
            .iter()
            .flatten()
            .copied()
            .filter(|&u| available(u, player))
            .map(|u| array.to_unique_id(u))
            .collect();
        let extended = ACTIVE.lock().as_ref().map(|s| (s.tags.clone(), s.recalled));
        if let Some((mut tags, recalled)) = extended {
            let before = tags.len();
            tags.retain(|&tag| resolve(array, tag, player).is_some());
            if tags.is_empty()
                || current.iter().any(|tag| !tags.contains(tag))
                || (current.is_empty() && (client[0].is_some() || tags.len() == before))
            {
                *ACTIVE.lock() = None;
            } else {
                let promoted = self.enabled & TRAIN != 0
                    && production::promote_available(&mut tags, array, player);
                if self.reset || tags.len() != before || promoted {
                    self.install(&tags, player, array, recalled && self.enabled & GROUPS != 0);
                }
                current = tags;
            }
        }
        self.reset = false;
        if self.cycle_kind.is_some_and(|kind| {
            current.is_empty()
                || current.iter().any(|&tag| {
                    !self.cycle.contains(&tag)
                        || resolve(array, tag, player).is_none_or(|u| u.id() != kind)
                })
        }) {
            self.cycle_kind = None;
            self.cycle.clear();
        }
        for action in std::mem::take(&mut self.pending) {
            let previous_click = self.building_click.take();
            let owned = unsafe { bw::get_bw().active_units() }.filter(|&u| available(u, player));
            let recalled = matches!(action, Action::Group(..));
            let mut tags: Vec<u32> = match action {
                Action::Portrait(tag, click) => {
                    let Some(unit) = resolve(array, tag, player) else {
                        continue;
                    };
                    if !current.contains(&tag) || !self.can_use_keys {
                        continue;
                    }
                    match click {
                        SelectedUnitClick::Pick(_) => vec![tag],
                        SelectedUnitClick::Deselect(_) => {
                            current.iter().copied().filter(|&t| t != tag).collect()
                        }
                        SelectedUnitClick::PickKind(_) => current
                            .iter()
                            .copied()
                            .filter(|&t| {
                                resolve(array, t, player).is_some_and(|u| u.id() == unit.id())
                            })
                            .collect(),
                        SelectedUnitClick::Follow(_) => {
                            unsafe {
                                bw::get_bw().center_screen(&unit.position());
                            }
                            continue;
                        }
                    }
                }
                Action::Army => owned
                    .filter(|u| {
                        u.is_completed()
                            && !u.id().is_building()
                            && !u.id().is_worker()
                            && !matches!(
                                u.id(),
                                unit::OVERLORD
                                    | unit::LARVA
                                    | unit::EGG
                                    | unit::COCOON
                                    | unit::LURKER_EGG
                            )
                    })
                    .map(|u| array.to_unique_id(u))
                    .collect(),
                Action::Idle => {
                    let Some(tag) = self.workers.next_idle() else {
                        continue;
                    };
                    let Some(u) = resolve(array, tag, player) else {
                        continue;
                    };
                    unsafe {
                        bw::get_bw().center_screen(&u.position());
                    }
                    vec![tag]
                }
                Action::Group(index, store, add, at) => {
                    // Loaded units remain in their group until they can be selected again.
                    self.groups[index].retain(|&tag| {
                        array
                            .get_by_unique_id(tag)
                            .is_some_and(|u| u.player() == player)
                    });
                    if store || add {
                        self.last_recall = None;
                        let group = &mut self.groups[index];
                        if store {
                            group.clear();
                        }
                        for &tag in &current {
                            if !group.contains(&tag) && group.len() < limit(self.enabled) {
                                group.push(tag);
                            }
                        }
                        continue;
                    }
                    if recalled_twice(&mut self.last_recall, index, at)
                        && let Some(first) = self.groups[index]
                            .iter()
                            .find_map(|&tag| resolve(array, tag, player))
                    {
                        unsafe {
                            bw::get_bw().center_screen(&first.position());
                        }
                    }
                    self.groups[index].clone()
                }
                Action::Cycle => {
                    if self.cycle_kind.is_none() {
                        self.cycle = current.clone();
                    }
                    let mut kinds = Vec::new();
                    for &tag in &self.cycle {
                        if let Some(u) = resolve(array, tag, player)
                            && !kinds.contains(&u.id())
                        {
                            kinds.push(u.id());
                        }
                    }
                    if kinds.is_empty() {
                        continue;
                    }
                    let index = self
                        .cycle_kind
                        .and_then(|kind| kinds.iter().position(|&k| k == kind))
                        .map_or(0, |i| (i + 1) % kinds.len());
                    let kind = kinds[index];
                    self.cycle_kind = Some(kind);
                    self.cycle
                        .iter()
                        .copied()
                        .filter(|&tag| resolve(array, tag, player).is_some_and(|u| u.id() == kind))
                        .collect()
                }
                Action::ToggleBuilding(saved, clicked) => {
                    if !self.can_use_keys || self.enabled & BUILDINGS == 0 {
                        continue;
                    }
                    let Some(tags) = toggle_building(saved, clicked, limit(self.enabled), |tag| {
                        resolve(array, tag, player)
                            .map(|u| u.id())
                            .filter(|id| id.is_building())
                    }) else {
                        continue;
                    };
                    if tags == current {
                        continue;
                    }
                    tags
                }
                Action::SameType(pos, time) => {
                    let scale = width / view.width.max(1) as f32;
                    if !self.can_use_keys || pos.y >= view.height as f32 * scale {
                        continue;
                    }
                    let Some(first) = client[0].filter(|&u| available(u, player)) else {
                        continue;
                    };
                    let near_pointer = |unit: Unit| {
                        let bounds = unit.collision_rect();
                        let center = screen_point(view, unit, width);
                        let size = egui::vec2(
                            f32::from(bounds.right - bounds.left),
                            f32::from(bounds.bottom - bounds.top),
                        );
                        // Unit art can extend beyond the collision box. An empty click elsewhere
                        // on the map must not expand an unchanged twelve-unit control group.
                        Rect::from_center_size(center, size * scale)
                            .expand(16.0 * scale)
                            .contains(pos)
                    };
                    let kind = selection_kind(first.id());
                    let clicked = array.to_unique_id(first);
                    let primary = if first.id().is_building() {
                        // SC:R selects one building on either click. Raw mouse input delivers
                        // two ordinary presses, so pair releases using the system interval.
                        if self.enabled & BUILDINGS == 0
                            || !view.contains(&first.position())
                            || !near_pointer(first)
                        {
                            continue;
                        }
                        let click = BuildingClick {
                            tag: clicked,
                            pos,
                            time,
                        };
                        let interval = unsafe { winapi::um::winuser::GetDoubleClickTime() };
                        if !previous_click.is_some_and(|c| {
                            click.follows(&c, Duration::from_millis(interval.into()))
                        }) {
                            self.building_click = Some(click);
                            continue;
                        }
                        std::slice::from_ref(&clicked)
                    } else {
                        // Keep SC:R's first twelve in order for unit double-clicks and Ctrl-clicks.
                        if self.enabled & LIMIT == 0
                            || current.len() != 12
                            || !client
                                .iter()
                                .flatten()
                                .all(|u| u.id() == kind && view.contains(&u.position()))
                        {
                            continue;
                        }
                        current.as_slice()
                    };
                    let candidates = owned
                        .filter(|u| selection_kind(u.id()) == kind && view.contains(&u.position()))
                        .map(|u| (array.to_unique_id(u), near_pointer(u)));
                    let Some(tags) =
                        extend_type_selection(primary, candidates, limit(self.enabled))
                    else {
                        continue;
                    };
                    tags
                }
                Action::Box(rect, shift, saved) => {
                    let wide = self.projection.is_some_and(|p| p.wide);
                    let mut found: Vec<_> = owned
                        .filter(|&u| {
                            let pos = u.position();
                            if rect.contains(pos2(pos.x.into(), pos.y.into())) {
                                return true;
                            }
                            // A unit can straddle the very last column or row of the view.
                            if !wide {
                                return false;
                            }
                            let bounds = u.collision_rect();
                            rect.intersects(Rect::from_min_max(
                                pos2(bounds.left.into(), bounds.top.into()),
                                pos2(bounds.right.into(), bounds.bottom.into()),
                            ))
                        })
                        .collect();
                    let buildings = found.iter().all(|u| u.id().is_building());
                    if buildings && self.enabled & BUILDINGS == 0 {
                        continue;
                    }
                    found.retain(|u| u.id().is_building() == buildings);
                    let base = if !shift {
                        Vec::new()
                    } else if saved.is_empty() {
                        current.clone()
                    } else {
                        saved
                    };
                    let found: Vec<_> = found.into_iter().map(|u| array.to_unique_id(u)).collect();
                    let Some(selected) =
                        box_selection(base, &found, &current, buildings, wide, limit(self.enabled))
                    else {
                        continue;
                    };
                    selected
                }
            };
            tags.truncate(limit(self.enabled));
            if !tags.is_empty() {
                self.install(&tags, player, array, recalled);
                current = tags;
            }
        }
    }

    pub(super) fn draw_workers(&mut self, ui: &egui::Ui, bw: &BwVars) -> Option<Rect> {
        if self.allowed & IDLE == 0 || bw.units.is_none() {
            return None;
        }
        let enabled = self.enabled & IDLE != 0;
        let show_total = workers::position_resources(bw, ui.ctx().viewport_rect(), enabled);
        if !enabled || !self.can_use_keys {
            return None;
        }
        // Over the minimap's piece of a split console, which is lower than the console's minimap.
        let above = split_hud::current_layout().map(|layout| {
            let screen = ui.ctx().viewport_rect();
            let [left, _, _] = layout.solid(split_hud::MINIMAP);
            let top = layout.art_top(split_hud::MINIMAP);
            pos2(
                screen.left() + left * screen.width() + 6.0,
                screen.top() + (1.0 - top) * screen.height(),
            )
        });
        let button = self
            .workers
            .draw(ui, bw, show_total, above, self.idle_key)?;
        if button.clicked() {
            self.pending.push(Action::Idle);
        }
        Some(button.rect)
    }

    /// The size of the split console in percent and whether it shows the race's own art, while
    /// the player has it split.
    pub(super) fn split_console(&self, bw: &BwVars) -> Option<(u8, bool)> {
        (self.split && self.show_controls && bw.game_started && !bw.is_replay_or_obs)
            .then_some((self.console_percent, self.race_art))
    }

    pub(super) fn draw(
        &mut self,
        ui: &egui::Ui,
        bw: &BwVars,
        menu: bool,
        feedback_available: bool,
    ) -> Option<Rect> {
        if !self.show_controls {
            return None;
        }
        let ctx = ui.ctx();
        let screen = ctx.viewport_rect();
        if !menu {
            self.feedback_requested = false;
            if !self.can_use_keys {
                return None;
            }
            if self.enabled & ZOOM != 0
                && self
                    .zoom_notice
                    .is_some_and(|at| at.elapsed().as_secs_f32() < 2.0)
            {
                ui.painter().text(
                    pos2(screen.center().x, 68.0),
                    egui::Align2::CENTER_TOP,
                    self.camera.status(bw.is_hd),
                    egui::FontId::proportional(16.0),
                    Color32::WHITE,
                );
            }
            let array = bw.units?;
            let extended = ACTIVE
                .lock()
                .as_ref()
                .filter(|s| s.tags.len() > s.primary_size())
                .map(|s| (s.buildings, s.tags.clone()));
            let (buildings, tags) = extended?;
            let painter = ctx.layer_painter(egui::LayerId::background());
            let mut portraits = Vec::with_capacity(tags.len());
            for tag in tags {
                let Some(u) = resolve(array, tag, bw.local_player_id) else {
                    continue;
                };
                portraits.push((tag, player_portrait(bw, u)));
            }
            painter.text(
                pos2(screen.center().x, 42.0),
                egui::Align2::CENTER_TOP,
                format!("{} selected", portraits.len()),
                egui::FontId::proportional(16.0),
                Color32::WHITE,
            );
            let mut panel = selection_panel(bw, screen, buildings, portraits.len());
            if let Some(layout) = split_hud::current_layout() {
                panel = shown_in_piece(&layout, split_hud::STATUS, panel, screen);
            }
            if let Some(click) = render_player_selection(ui, panel, &portraits) {
                let index = match click {
                    SelectedUnitClick::Pick(i)
                    | SelectedUnitClick::Deselect(i)
                    | SelectedUnitClick::PickKind(i)
                    | SelectedUnitClick::Follow(i) => i,
                };
                self.pending
                    .push(Action::Portrait(portraits[index].0, click));
            }
            return Some(panel);
        }
        let before = self.enabled;
        let window = egui::Window::new("PsiLink")
            .id(egui::Id::new("rally-controls"))
            .anchor(egui::Align2::LEFT_CENTER, [14.0, 0.0])
            .resizable(false)
            .collapsible(false)
            // Like the shell's other popup menus, stay above the game menu's full-screen
            // click shield. A click here must not dismiss F10 as an outside click.
            .order(egui::Order::Tooltip)
            .frame(
                egui::Frame::window(ui.style())
                    .fill(Color32::from_rgb(26, 21, 41))
                    .stroke((1.0, Color32::from_rgb(86, 49, 194)))
                    .inner_margin(12.0),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.strong("Personal controls");
                let mut toggled = ui.checkbox(&mut self.split, "Split console").changed();
                let mut resized = false;
                if self.split {
                    toggled |= ui.checkbox(&mut self.race_art, "Race art").changed();
                    let slider = ui.add(
                        egui::Slider::new(&mut self.console_percent, split_hud::SCALE_PERCENT)
                            .suffix("%")
                            .text("Console size"),
                    );
                    // Saved once the handle is let go, not for every step of a drag.
                    resized = slider.drag_stopped() || (slider.changed() && !slider.dragged());
                }
                if toggled || resized {
                    split_hud::save_prefs(self.split, self.console_percent, self.race_art);
                }
                for (flag, label) in [
                    (ZOOM, "Extended zoom (up to 2×)"),
                    (LIMIT, "Expanded selection"),
                    (BUILDINGS, "Multiple buildings"),
                    (GROUPS, "Extended control groups"),
                    (ARMY, "F2 · Select army"),
                    (IDLE, "Worker counts and idle button"),
                    (CYCLE, "Tab · Cycle types"),
                    (TRAIN, "Distribute training and upgrades"),
                    (AUTO_MINE, "Auto-mine at resource rally points"),
                ] {
                    if self.allowed & flag == 0 {
                        continue;
                    }
                    let mut on = self.enabled & flag != 0;
                    if ui.checkbox(&mut on, label).changed() {
                        if on {
                            self.enabled |= flag & self.allowed;
                        } else {
                            self.enabled &= !flag;
                        }
                        if on && flag == TRAIN {
                            self.enabled |= BUILDINGS;
                        }
                        if !on && flag == BUILDINGS {
                            self.enabled &= !TRAIN;
                        }
                        if flag == ARMY {
                            save_key_prefs(|keys| keys.0 = on);
                        }
                    }
                    if flag == IDLE && on {
                        ui.indent("rally-idle-key", |ui| {
                            let key = ui.checkbox(&mut self.idle_key, "F3 · Cycle idle workers");
                            if key.changed() {
                                let on = self.idle_key;
                                save_key_prefs(|keys| keys.1 = on);
                            }
                        });
                    }
                }
                let own_keys = self.allowed & (ARMY | IDLE) != 0;
                let both_taken =
                    self.enabled & ARMY != 0 && self.enabled & IDLE != 0 && self.idle_key;
                if own_keys && !both_taken {
                    ui.weak("F2 and F3 jump to saved views unless turned on here");
                }
                if self.enabled & ZOOM != 0 {
                    ui.add(
                        egui::Slider::new(&mut self.camera.width, 1.0..=MAX_VIEW_WIDTH)
                            .fixed_decimals(2)
                            .suffix("×")
                            .text("View width"),
                    );
                    ui.label(self.camera.status(bw.is_hd));
                    ui.label("Mouse wheel down to zoom out, up to zoom in");
                }
                ui.horizontal(|ui| {
                    if ui.button("All off").clicked() {
                        self.enabled = 0;
                    }
                    if ui.button("Lobby defaults").clicked() {
                        let (army_key, idle_key) = *KEY_PREFS.lock();
                        self.enabled = starting_controls(self.allowed, army_key);
                        self.idle_key = idle_key;
                        self.camera.width =
                            (DEFAULT_VIEW_WIDTH / bw.view_height).min(MAX_VIEW_WIDTH);
                        self.split = true;
                        self.console_percent = split_hud::DEFAULT_SCALE_PERCENT;
                        self.race_art = false;
                        split_hud::save_prefs(self.split, self.console_percent, self.race_art);
                    }
                });
                if feedback_available {
                    ui.separator();
                    if self.feedback_requested {
                        ui.label("Feedback form open in the launcher");
                    } else if ui.button("Open feedback in launcher").clicked() {
                        use crate::game_thread::{GameThreadMessage, send_game_msg_to_async};
                        send_game_msg_to_async(GameThreadMessage::OpenFeedback);
                        self.feedback_requested = true;
                    }
                }
            });
        self.reset |= before != self.enabled;
        window.map(|w| w.response.rect)
    }
}

/// Where a rect over the console, in the overlay's points, is shown in one of the split console's
/// pieces.
fn shown_in_piece(layout: &Layout, piece: usize, rect: Rect, screen: Rect) -> Rect {
    let (w, h) = (screen.width().max(1.0), screen.height().max(1.0));
    let shown = |p: Pos2| {
        let [x, y] = layout.to_screen(piece, [p.x / (w * layout.view_height), 1.0 - p.y / h]);
        pos2(x * w, (1.0 - y) * h / layout.view_height)
    };
    Rect::from_two_pos(shown(rect.min), shown(rect.max))
}

/// Preserve the Shift selection and native primary order before filling any missed slots.
/// On wide displays even boxes fitting in the native twelve slots can be clipped.
fn box_selection(
    mut selected: Vec<u32>,
    found: &[u32],
    current: &[u32],
    buildings: bool,
    wide: bool,
    cap: usize,
) -> Option<Vec<u32>> {
    if found.is_empty() {
        return None;
    }
    for &tag in current.iter().filter(|t| found.contains(t)).chain(found) {
        if selected.len() >= cap {
            break;
        }
        if !selected.contains(&tag) {
            selected.push(tag);
        }
    }
    let native_limit = if buildings { 1 } else { 12 };
    ((selected.len() > native_limit || (wide && !buildings))
        && selected.iter().any(|tag| !current.contains(tag)))
    .then_some(selected)
}

fn screen_point(view: MapView, u: Unit, width: f32) -> Pos2 {
    let pos = u.position();
    let scale = width / view.width.max(1) as f32;
    pos2(
        (pos.x as f32 - view.left as f32) * scale,
        (pos.y as f32 - view.top as f32) * scale,
    )
}

/// SC:R dialogs use a 480-high canvas, with the horizontal extent set by the aspect ratio.
/// Preserve the queue and cancel buttons of the primary building by placing its group above it.
fn selection_panel(bw: &BwVars, screen: Rect, buildings: bool, count: usize) -> Rect {
    let scale = screen.height() / 480.0;
    let stat = bw::iter_dialogs(bw.dialogs.first())
        .find(|d| d.as_control().string() == "StatData")
        .map(|d| d.as_control().screen_coords());
    let mut panel = if let Some(r) = stat {
        Rect::from_min_max(
            pos2(r.left as f32 * scale, r.top as f32 * scale),
            pos2((r.right + 1) as f32 * scale, (r.bottom + 1) as f32 * scale),
        )
    } else {
        Rect::from_center_size(
            pos2(screen.center().x - 40.0 * scale, 423.0 * scale),
            egui::vec2(206., 78.) * scale,
        )
    };
    if buildings {
        let rows = count.div_ceil(6).clamp(1, 4);
        panel = panel.with_max_y(panel.top() + (rows as f32 * 20.0 + 4.0) * scale);
        panel = panel.translate(egui::vec2(0., -panel.height()));
    }
    panel
}

#[cfg(test)]
mod group_recall_tests {
    use super::*;

    #[test]
    fn orders_reselect_live_carriers_even_after_losing_the_leader() {
        let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
        let mut slots: [bw::Unit; 18] = unsafe { std::mem::zeroed() };
        for slot in &mut slots {
            slot.flingy.sprite = &raw mut sprite;
            slot.unit_id = unit::CARRIER.0;
            slot.order = bw_dat::order::PLAYER_GUARD.0;
        }
        slots[0].minor_unique_index = 1;
        slots[1].unit_id = unit::INTERCEPTOR.0;
        slots[2].player = 1;
        let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
        for size in [9, 15, 18] {
            let group = Selection {
                tags: (1..=size).collect(),
                recalled: true,
                ..Default::default()
            };
            let primary = select(&(4..=size.min(15)).collect::<Vec<_>>());
            for order in [id::RIGHT_CLICK_EXTENDED, id::TARGETED_ORDER_EXTENDED, 0x1b] {
                let packets =
                    selection_orders(&group, array, &[order], std::iter::empty()).unwrap();
                let live = (4..=size.min(15)).map(|tag| *array.get_by_unique_id(tag).unwrap());
                let synced = selection_orders(&group, array, &[order], live).unwrap();
                assert_eq!(synced, packets[1..]);
                if size <= 15 {
                    assert_eq!(packets, [primary.clone(), vec![order]]);
                } else {
                    assert_eq!(
                        packets,
                        [
                            primary.clone(),
                            vec![order],
                            select(&[16, 17, 18]),
                            vec![order],
                            primary.clone()
                        ]
                    );
                }
            }
        }
    }

    #[test]
    fn wide_drags_include_both_edges_and_keep_the_map_origin_while_scrolling() {
        for width in [2150.0, 3440.0, 5120.0] {
            for edge in [0.0, width - 1.0] {
                let mut projection = Projection {
                    view: MapView {
                        left: 100,
                        top: 200,
                        width: 1706,
                        height: 480,
                    },
                    width,
                    wide: true,
                };
                let mut controls = Controls {
                    can_use_keys: true,
                    projection: Some(projection),
                    ..Default::default()
                };
                controls.pointer(pos2(width / 2.0, 100.0), true, Modifiers::NONE);
                projection.view.left = if edge == 0.0 { 60 } else { 140 };
                controls.projection = Some(projection);
                controls.pointer(pos2(edge, 300.0), false, Modifiers::NONE);
                let [Action::Box(rect, false, _)] = controls.pending.as_slice() else {
                    panic!("missing drag")
                };
                assert!(rect.contains(pos2(953.0, 290.0)));
                let x = if edge == 0.0 { 61.0 } else { 1844.0 };
                assert!(rect.contains(pos2(x, 290.0)));
            }
        }
    }

    #[test]
    fn wide_boxes_fill_missed_slots_in_native_order_up_to_the_lobby_limit() {
        let found: Vec<_> = (1..=20).collect();
        let small = &found[..2];
        assert_eq!(
            box_selection(vec![], small, &[2], false, true, 12),
            Some(vec![2, 1])
        );
        assert_eq!(
            box_selection(vec![3, 1], small, &[2], false, true, 12),
            Some(vec![3, 1, 2])
        );
        assert_eq!(box_selection(vec![], small, &[2, 1], false, true, 12), None);
        assert_eq!(box_selection(vec![], small, &[1], false, false, 12), None);
        assert_eq!(box_selection(vec![], &[1], &[], true, true, 12), None);
        for cap in [12, 16] {
            let selected = box_selection(vec![], &found, &[20, 19], false, true, cap).unwrap();
            assert_eq!(&selected[..2], &[20, 19]);
            assert_eq!(&selected[2..], &found[..cap - 2]);
        }
    }

    #[test]
    fn f2_and_f3_stay_the_game_s_until_the_player_takes_them() {
        let allowed = controls(VERSION | ARMY | IDLE);
        assert_eq!(starting_controls(allowed, false), IDLE);
        assert_eq!(starting_controls(allowed, true), ARMY | IDLE);
        let mut controls = Controls {
            allowed,
            enabled: starting_controls(allowed, false),
            can_use_keys: true,
            ..Default::default()
        };
        for key in [0x71, 0x72] {
            assert!(!controls.key(key, Modifiers::NONE));
        }
        controls.enabled |= ARMY;
        controls.idle_key = true;
        for key in [0x71, 0x72] {
            assert!(controls.key(key, Modifiers::NONE));
            // Saving a view with Shift is the game's either way.
            assert!(!controls.key(key, Modifiers::SHIFT));
        }
        assert!(matches!(
            controls.pending.as_slice(),
            [Action::Army, Action::Idle]
        ));
    }

    #[test]
    fn a_group_key_pressed_twice_in_a_row_centers_on_the_group() {
        let start = Instant::now();
        let ms = |n| start + Duration::from_millis(n);
        let mut last = None;
        assert!(!recalled_twice(&mut last, 1, ms(0)));
        assert!(recalled_twice(&mut last, 1, ms(200)));
        assert!(recalled_twice(&mut last, 1, ms(400)));
        // Another group's key, or the same key pressed again too late, only selects.
        assert!(!recalled_twice(&mut last, 2, ms(500)));
        assert!(!recalled_twice(&mut last, 2, ms(1100)));
    }
}
