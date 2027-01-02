//! Local controls for opt-in private lobbies. Never put a raw unit pointer in retained state.
//! Each order is issued through the game's normal local selection and command path.
mod larva;
mod mining;
mod plan;
#[cfg(test)]
mod pointer_tests;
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
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub(super) use larva::select_larva;
pub(super) use production::production_ran;

#[derive(Default)]
struct Selection {
    tags: Vec<u32>,
    player: u8,
    buildings: bool,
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

/// How many selections SC:R itself has sent. It sends one when a mouse release changes what is
/// selected, and never for a release it took as the target of an order, so a change in this count
/// across a release is the game's own word that the release selected something.
static NATIVE_SELECTS: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// Set while a selection made here is sent, which passes through the same hook as SC:R's own.
    static SENDING_SELECTION: Cell<bool> = const { Cell::new(false) };
}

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

    /// Losing a primary unit to combat leaves the rest of the group selected. Picking a
    /// smaller set of surviving units replaces the group, even if every pick is a member.
    fn keeps_primary(&self, current: &[u32], array: UnitArray) -> bool {
        current.iter().all(|tag| self.tags.contains(tag))
            && self
                .tags
                .iter()
                .take(self.primary_size())
                .all(|tag| current.contains(tag) || resolve(array, *tag, self.player).is_none())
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
            SENDING_SELECTION.set(true);
            (game.send_command)(command.as_ptr(), command.len());
            SENDING_SELECTION.set(false);
        }
        // Even a single corrected map pick can receive an order before the
        // simulation catches up. Keep it until the player changes selection.
        if !self.buildings || self.tags.len() > n {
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
    let selects = matches!(
        op,
        id::SELECT
            | id::SELECT_EXTENDED
            | id::SELECT_ADD
            | id::SELECT_ADD_EXTENDED
            | id::SELECT_REMOVE
            | id::SELECT_REMOVE_EXTENDED
    ) || (op == id::HOTKEY && command.get(1) == Some(&1));
    if selects && !SENDING_SELECTION.get() {
        NATIVE_SELECTS.fetch_add(1, Ordering::Relaxed);
    }
    let mut active = ACTIVE.lock();
    mining::manual_order(op, active.as_ref());
    let selection = active.as_mut()?;
    match op {
        _ if selects || op == id::LEAVE_GAME => {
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
    // A second input can arrive before the next draw reconciles the local group.
    // Never redirect its order to a stale group after a fresh native pick.
    let client = unsafe { game.client_selection() };
    let current: Vec<_> = client
        .iter()
        .flatten()
        .map(|&u| array.to_unique_id(u))
        .collect();
    if !selection.keeps_primary(&current, array) {
        *active = None;
        return None;
    }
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
    (!tags.is_empty()).then(|| batches(&tags, selection.buildings, reselect, command))
}

/// An upgrade can change the available commands without changing which bases are
/// selected together. Keep the real unit IDs for the command card and production.
fn selection_kind(id: bw_dat::UnitId) -> bw_dat::UnitId {
    match id {
        unit::LAIR | unit::HIVE => unit::HATCHERY,
        _ => id,
    }
}

pub(super) struct MapClicks {
    pub(super) is_selecting: Option<super::Value<u8>>,
    pub(super) find_unit_for_click: Option<unsafe extern "C" fn(u32, u32) -> *mut bw::Unit>,
}

impl MapClicks {
    fn selecting(&self) -> Option<bool> {
        self.is_selecting
            .as_ref()
            .map(|v| unsafe { v.resolve() != 0 })
    }

    /// The unit under a point of the map. Without SC:R's own hit test, the first unit whose
    /// bounds hold the point stands in for it, which is exact for buildings.
    fn hit(&self, map: Pos2) -> Option<Unit> {
        let game = bw::get_bw();
        unsafe {
            if !(0.0..game.map_width_pixels.resolve() as f32).contains(&map.x)
                || !(0.0..game.map_height_pixels.resolve() as f32).contains(&map.y)
            {
                return None;
            }
            match self.find_unit_for_click {
                Some(find) => Unit::from_ptr(find(map.x as u32, map.y as u32)),
                None => game.active_units().find(|&u| unit_bounds(u).contains(map)),
            }
        }
    }
}

/// Valid only during one window message. Queued actions keep unit tags, never pointers.
struct MapInput {
    player: u8,
    array: UnitArray,
    units: bw::unit::UnitIterator,
    client: [Option<Unit>; 12],
    selecting: Option<bool>,
    hit: Option<Unit>,
}

impl MapInput {
    /// The player's own unit or building under the pointer, by the game's own hit test.
    fn own_hit(&self) -> Option<u32> {
        self.hit
            .filter(|&u| available(u, self.player))
            .map(|u| self.array.to_unique_id(u))
    }

    /// The player's units and buildings the view shows, each with the kind it is selected as, in
    /// the order SC:R keeps them. Taken as the button comes up: by the next frame both the camera
    /// and the units can have moved.
    fn visible(&self, projection: Projection) -> Vec<(u32, bw_dat::UnitId)> {
        let view = projection.visible();
        self.units
            .filter(|&u| {
                available(u, self.player)
                    && (projection.view.contains(&u.position())
                        || (!u.id().is_building() && view.intersects(unit_bounds(u))))
            })
            .map(|u| (self.array.to_unique_id(u), selection_kind(u.id())))
            .collect()
    }

    fn selected(&self) -> Vec<u32> {
        self.client
            .iter()
            .flatten()
            .map(|&u| self.array.to_unique_id(u))
            .collect()
    }

    /// The window receives the release before SC:R finishes its selection. Save the primary
    /// building even when it is the only one, since only groups have an entry in ACTIVE.
    fn shift_building_click(&self, mut saved: Vec<u32>) -> Option<Action> {
        let primary = self.client[0]?;
        if !primary.id().is_building() || !available(primary, self.player) {
            return None;
        }
        let first = self.array.to_unique_id(primary);
        if saved.is_empty() {
            saved.push(first);
        } else if saved[0] != first {
            return None;
        }
        let hit = self.hit?;
        if !hit.id().is_building() || !available(hit, self.player) {
            return None;
        }
        Some(Action::ToggleBuilding(saved, self.array.to_unique_id(hit)))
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

struct Click {
    tag: u32,
    pos: Pos2,
    time: Instant,
}

impl Click {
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
            controls.test_pointer(pos, true, modifiers);
            controls.test_pointer(pos, false, modifiers);
            assert!(controls.pending.is_empty());
        }
        controls.test_pointer(pos, true, Modifiers::SHIFT);
        controls.cancel_drag();
        controls.test_pointer(pos, false, Modifiers::SHIFT);
        assert!(controls.pending.is_empty());
        controls.test_pointer(pos, true, Modifiers::SHIFT);
        controls.test_pointer(pos2(130.0, 100.0), false, Modifiers::SHIFT);
        assert!(matches!(
            controls.pending.as_slice(),
            [Action::Box(BoxGesture {
                adds_to: Some(_),
                ..
            })]
        ));
    }

    #[test]
    fn both_clicks_of_a_double_click_are_noted_whatever_the_unit_limit() {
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
                }),
                ..Controls::default()
            };
            for _ in 0..2 {
                controls.test_pointer(pos, true, Modifiers::NONE);
                controls.test_pointer(pos, false, Modifiers::NONE);
            }
            assert!(matches!(
                controls.pending.as_slice(),
                [Action::Click(..), Action::Click(..)]
            ));
            let selected = extended(&[60], 1..=60, limit(enabled));
            assert_eq!(selected.len(), cap as usize);
            assert_eq!(selected[0], 60);
            assert!(!selected[1..].contains(&60));
        }
    }

    #[test]
    fn only_a_quick_second_click_on_the_same_building_counts() {
        let interval = Duration::from_millis(400);
        let start = Instant::now();
        let click = |tag, x, ms| Click {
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
}

/// A drag can scroll the view between its endpoints. Project each corner through the
/// camera that displayed it, using the full displayed width even on ultrawide monitors.
#[derive(Clone, Copy)]
struct Projection {
    view: MapView,
    width: f32,
}

impl Projection {
    fn visible(self) -> Rect {
        Rect::from_min_size(
            pos2(self.view.left as f32, self.view.top as f32),
            egui::vec2(self.view.width as f32, self.view.height as f32),
        )
    }

    fn map_point(self, pos: Pos2) -> Pos2 {
        let units = self.view.width as f32 / self.width.max(1.0);
        pos2(self.view.left as f32, self.view.top as f32) + pos.to_vec2() * units
    }
}

struct DragStart {
    screen: Pos2,
    map: Pos2,
    /// The whole group selected as the button went down, when it is one made here.
    saved: Vec<u32>,
    modifiers: Modifiers,
    /// The player's own unit or building under the pointer.
    hit: Option<u32>,
}

impl DragStart {
    fn rect(&self, pos: Pos2, map: Pos2) -> Option<Rect> {
        (self.screen.distance(pos) > 5.0).then(|| Rect::from_two_pos(self.map, map))
    }
}

/// A box dragged over the map, as it stood when the button came up. SC:R handles the release
/// after that, and what it selected is read back before anything is added to it.
struct BoxGesture {
    /// The player's units and buildings the box touched.
    found: Vec<u32>,
    /// With Shift held, the selection the box adds to: the whole group when it is one made here.
    adds_to: Option<Vec<u32>>,
    /// Whether SC:R had its selection box up, when that can be read.
    selecting: Option<bool>,
    /// [`NATIVE_SELECTS`] before SC:R handled the release.
    selects: u32,
}

/// A click on the map that didn't become a drag, as it stood when the button came up.
struct ClickGesture {
    pos: Pos2,
    time: Instant,
    /// The player's own unit or building under the pointer at the release, or else at the press.
    hit: Option<u32>,
    ctrl: bool,
    visible: Vec<(u32, bw_dat::UnitId)>,
    /// [`NATIVE_SELECTS`] before SC:R handled the release.
    selects: u32,
}

/// SC:R's own box takes every unit it touches, not only those whose middle is inside it.
fn in_box(rect: Rect, u: Unit) -> bool {
    let pos = u.position();
    rect.contains(pos2(pos.x.into(), pos.y.into())) || rect.intersects(unit_bounds(u))
}

fn unit_bounds(u: Unit) -> Rect {
    let bounds = u.collision_rect();
    Rect::from_min_max(
        pos2(bounds.left.into(), bounds.top.into()),
        pos2(bounds.right.into(), bounds.bottom.into()),
    )
}

enum Action {
    Portrait(u32, SelectedUnitClick),
    Army,
    Idle,
    Cycle,
    /// A number key: the group, whether Ctrl and Shift were held, and when it was pressed.
    Group(usize, bool, bool, Instant),
    Click(ClickGesture),
    ToggleBuilding(Vec<u32>, u32),
    Box(BoxGesture),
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
    last_click: Option<Click>,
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
        // SC:R's own selection is complete unless the lobby allows more than it can hold.
        if !self.can_use_keys || self.enabled & (LIMIT | BUILDINGS) == 0 {
            return;
        }
        let game = bw::get_bw();
        let clicks = &game.map_clicks;
        let player = unsafe { game.local_unique_player_id.resolve() as u8 };
        let Some(array) = (unsafe { game.unit_array() }) else {
            self.cancel_drag();
            return;
        };
        let input = MapInput {
            player,
            array,
            units: unsafe { game.active_units() },
            client: unsafe { game.client_selection() },
            selecting: clicks.selecting(),
            hit: clicks.hit(projection.map_point(pos)),
        };
        self.map_pointer(projection, pos, pressed, modifiers, input);
    }

    /// Notes a press or release of the left button over the map. SC:R handles the message after
    /// this, so a release is only recorded here: what it adds to SC:R's own selection is decided
    /// once SC:R has made that selection, in [`Self::apply_selection`].
    fn map_pointer(
        &mut self,
        projection: Projection,
        pos: Pos2,
        pressed: bool,
        modifiers: Modifiers,
        input: MapInput,
    ) {
        let map = projection.map_point(pos);
        if pressed {
            self.start = Some(DragStart {
                screen: pos,
                map,
                saved: ACTIVE
                    .lock()
                    .as_ref()
                    .map(|s| s.tags.clone())
                    .unwrap_or_default(),
                modifiers,
                hit: input.own_hit(),
            });
            return;
        }
        let Some(start) = self.start.take() else {
            return;
        };
        let selects = NATIVE_SELECTS.load(Ordering::Relaxed);
        if let Some(rect) = start.rect(pos, map) {
            self.last_click = None;
            // An attack target, a building placement or a drag that began on the console can move
            // the mouse just as far, and SC:R has no selection box up for any of them.
            if input.selecting == Some(false) {
                return;
            }
            let found = input
                .units
                .filter(|&u| available(u, input.player) && in_box(rect, u))
                .map(|u| input.array.to_unique_id(u))
                .collect();
            let adds_to = modifiers.shift.then(|| match start.saved.is_empty() {
                true => input.selected(),
                false => start.saved,
            });
            self.pending.push(Action::Box(BoxGesture {
                found,
                adds_to,
                selecting: input.selecting,
                selects,
            }));
        } else if !projection.visible().contains(map) {
            self.last_click = None;
        } else if !modifiers.shift {
            self.pending.push(Action::Click(ClickGesture {
                pos,
                time: Instant::now(),
                hit: input.own_hit().or(start.hit),
                ctrl: modifiers.ctrl,
                visible: input.visible(projection),
                selects,
            }));
        } else {
            self.last_click = None;
            if self.enabled & BUILDINGS != 0
                && start.modifiers == Modifiers::SHIFT
                && modifiers == Modifiers::SHIFT
                && let Some(action) = input.shift_building_click(start.saved)
            {
                self.pending.push(action);
            }
        }
    }

    pub(super) fn cancel_drag(&mut self) {
        self.start = None;
        self.last_click = None;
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

    fn install(&self, tags: &[u32], player: u8, array: UnitArray) {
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
        self.apply_selection(player, array, &bw.client_selection);
    }

    /// BW dispatches orders between draws. Apply earlier mouse releases and group keys in
    /// message order so that even a click in the same frame uses the recalled selection.
    pub(super) fn before_input(&mut self) {
        if self.pending.is_empty() || !self.can_use_keys {
            return;
        }
        let game = bw::get_bw();
        unsafe {
            let player = game.local_unique_player_id.resolve() as u8;
            if player < 8
                && let Some(array) = game.unit_array()
            {
                self.apply_selection(player, array, &game.client_selection());
            }
        }
    }

    fn apply_selection(&mut self, player: u8, array: UnitArray, client: &[Option<Unit>; 12]) {
        let own = |client: &[Option<Unit>; 12]| -> Vec<u32> {
            client
                .iter()
                .flatten()
                .copied()
                .filter(|&u| available(u, player))
                .map(|u| array.to_unique_id(u))
                .collect()
        };
        // SC:R's own selection, and the whole group when it shows only the first of one.
        let mut native = own(client);
        let mut current = native.clone();
        let extended = {
            let mut active = ACTIVE.lock();
            if active
                .as_ref()
                .is_some_and(|s| s.player != player || !s.keeps_primary(&current, array))
            {
                *active = None;
            }
            active.as_ref().map(|s| s.tags.clone())
        };
        if let Some(mut tags) = extended {
            let before = tags.len();
            tags.retain(|&tag| resolve(array, tag, player).is_some());
            if tags.is_empty()
                || (current.is_empty() && (client[0].is_some() || tags.len() == before))
            {
                *ACTIVE.lock() = None;
            } else {
                let promoted = self.enabled & TRAIN != 0
                    && production::promote_available(&mut tags, array, player);
                if self.reset || tags.len() != before || promoted {
                    self.install(&tags, player, array);
                    native = own(&unsafe { bw::get_bw().client_selection() });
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
            if !matches!(action, Action::Click(_)) {
                self.last_click = None;
            }
            let owned = unsafe { bw::get_bw().active_units() }.filter(|&u| available(u, player));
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
                Action::Click(click) => {
                    let changed = NATIVE_SELECTS.load(Ordering::Relaxed) != click.selects;
                    let interval = unsafe { winapi::um::winuser::GetDoubleClickTime() };
                    let tags = click.select(
                        &native,
                        changed,
                        self.enabled,
                        Duration::from_millis(interval.into()),
                        &mut self.last_click,
                        |tag| {
                            resolve(array, tag, player)
                                .map(|u| (selection_kind(u.id()), u.id().is_building()))
                        },
                    );
                    match tags {
                        Some(tags) if !same_units(&tags, &current) => tags,
                        _ => continue,
                    }
                }
                Action::Box(drag) => {
                    let changed = NATIVE_SELECTS.load(Ordering::Relaxed) != drag.selects;
                    let tags = drag.select(&native, changed, self.enabled, |tag| {
                        resolve(array, tag, player).map(|u| u.id().is_building())
                    });
                    match tags {
                        Some(tags) if !same_units(&tags, &current) => tags,
                        _ => continue,
                    }
                }
            };
            tags.truncate(limit(self.enabled));
            if !tags.is_empty() {
                self.install(&tags, player, array);
                native = own(&unsafe { bw::get_bw().client_selection() });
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

impl ClickGesture {
    /// The group a click selects beyond what SC:R selected for it, if any. `native` is SC:R's own
    /// selection now that it has handled the release, `changed` whether it selected anything for
    /// it, `double_click` how soon a second click has to follow a first, and `kind` the kind each
    /// unit is selected as and whether it is a building, for those the player can still select.
    fn select(
        self,
        native: &[u32],
        changed: bool,
        enabled: u32,
        double_click: Duration,
        last: &mut Option<Click>,
        kind: impl Fn(u32) -> Option<(bw_dat::UnitId, bool)>,
    ) -> Option<Vec<u32>> {
        let previous = last.take();
        let same_kind = |kind| {
            self.visible
                .iter()
                .filter(move |&&(_, other)| other == kind)
                .map(|&(tag, _)| tag)
        };
        let building = self
            .hit
            .and_then(|tag| Some((tag, kind(tag).filter(|&(_, building)| building)?.0)));
        if let Some((tag, clicked)) = building {
            // SC:R selects the one building on either click of a double-click, and sends nothing
            // for the second, so the second is told by where and when it follows the first.
            if enabled & BUILDINGS == 0 || native != [tag] {
                return None;
            }
            let click = Click {
                tag,
                pos: self.pos,
                time: self.time,
            };
            if !self.ctrl && !previous.is_some_and(|first| click.follows(&first, double_click)) {
                // A single click picks this building out of a group it leads, which SC:R can't
                // tell from the building alone.
                *last = Some(click);
                return Some(vec![tag]);
            }
            let group = extended(&[tag], same_kind(clicked), limit(enabled));
            return (group.len() > 1).then_some(group);
        }
        // Only a double-click or a Ctrl-click has a click select twelve units of one kind, and
        // SC:R stops at twelve. Without a selection of its own the click was an order's target.
        let (selected, _) = kind(*native.first()?)?;
        if !changed
            || native.len() != 12
            || native
                .iter()
                .any(|&tag| kind(tag).map(|(kind, _)| kind) != Some(selected))
        {
            return None;
        }
        let group = extended(native, same_kind(selected), limit(enabled));
        (group.len() > native.len()).then_some(group)
    }
}

impl BoxGesture {
    /// The group a box selects beyond what SC:R selected for it, if any. `native` is SC:R's own
    /// selection now that it has handled the release, `changed` whether it selected anything for
    /// it, and `is_building` what each unit is, for those the player can still select.
    fn select(
        self,
        native: &[u32],
        changed: bool,
        enabled: u32,
        is_building: impl Fn(u32) -> Option<bool>,
    ) -> Option<Vec<u32>> {
        // When the selection box can't be read, a selection of SC:R's own tells a box from a
        // target.
        if !self.selecting.unwrap_or(changed) {
            return None;
        }
        let buildings = is_building(*native.first()?)?;
        let same_class = |tag: &u32| is_building(*tag) == Some(buildings);
        let base: Vec<u32> = self
            .adds_to
            .unwrap_or_default()
            .into_iter()
            .filter(same_class)
            .collect();
        // An empty box leaves SC:R's selection as it was, and adds nothing to it either.
        if base.is_empty() && !changed && !native.iter().all(|tag| self.found.contains(tag)) {
            return None;
        }
        let (slots, cap) = match buildings {
            true if enabled & BUILDINGS == 0 => (1, 1),
            true => (1, limit(enabled)),
            false => (12, limit(enabled)),
        };
        // SC:R's own selection is all of the box unless it filled every slot it has.
        let fills = native.len() == slots || !base.is_empty();
        let more = self
            .found
            .iter()
            .copied()
            .filter(|tag| fills && same_class(tag));
        Some(extended(&base, native.iter().copied().chain(more), cap))
    }
}

/// Whether two selections hold the same units, in any order.
fn same_units(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len() && a.iter().all(|tag| b.contains(tag))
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
    fn drags_reach_both_edges_of_any_screen_and_keep_the_map_origin_while_scrolling() {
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
                };
                let mut controls = Controls {
                    can_use_keys: true,
                    projection: Some(projection),
                    ..Default::default()
                };
                controls.test_pointer(pos2(width / 2.0, 100.0), true, Modifiers::NONE);
                projection.view.left = if edge == 0.0 { 60 } else { 140 };
                let end = pos2(edge, 300.0);
                let rect = controls
                    .start
                    .unwrap()
                    .rect(end, projection.map_point(end))
                    .unwrap();
                assert!(rect.contains(pos2(953.0, 290.0)));
                let x = if edge == 0.0 { 61.0 } else { 1844.0 };
                assert!(rect.contains(pos2(x, 290.0)));
            }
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
