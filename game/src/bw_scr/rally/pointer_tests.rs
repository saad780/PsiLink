use super::*;

impl Controls {
    pub(super) fn test_pointer(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        self.map_pointer(
            self.projection.unwrap(),
            pos,
            pressed,
            modifiers,
            MapInput::empty(),
        );
    }
}

impl MapInput {
    fn empty() -> Self {
        Self {
            player: 0,
            array: unsafe { UnitArray::new(std::ptr::dangling_mut(), 0) },
            units: bw::unit::UnitIterator::new(None),
            client: [None; 12],
            selecting: Some(true),
            hit: None,
        }
    }
}

fn camera() -> Projection {
    Projection {
        view: MapView {
            left: 0,
            top: 0,
            width: 853,
            height: 480,
        },
        width: 853.0,
    }
}

const CASUAL: u32 = BUILDINGS | (36 << 9);
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// Units 1 to 99 are marines, 100 to 199 zealots, 200 to 209 gateways, 210 to 219 the three tiers
/// of zerg base in turn, and nothing else can be selected. Each with the kind it is selected as
/// and whether it is a building: the game's own unit data isn't loaded here.
fn kind(tag: u32) -> Option<(bw_dat::UnitId, bool)> {
    match tag {
        1..=99 => Some((unit::MARINE, false)),
        100..=199 => Some((unit::ZEALOT, false)),
        200..=209 => Some((unit::GATEWAY, true)),
        210..=219 => {
            let tier = [unit::HATCHERY, unit::LAIR, unit::HIVE][tag as usize % 3];
            Some((selection_kind(tier), true))
        }
        _ => None,
    }
}

fn is_building(tag: u32) -> Option<bool> {
    kind(tag).map(|(_, building)| building)
}

fn click(hit: Option<u32>, ctrl: bool, ms: u64, visible: &[u32]) -> ClickGesture {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    ClickGesture {
        pos: pos2(100.0, 100.0),
        time: *START + Duration::from_millis(ms),
        hit,
        ctrl,
        visible: visible
            .iter()
            .map(|&tag| (tag, kind(tag).unwrap().0))
            .collect(),
        selects: 0,
    }
}

fn boxed(found: Vec<u32>, adds_to: Option<Vec<u32>>) -> BoxGesture {
    BoxGesture {
        found,
        adds_to,
        selecting: Some(true),
        selects: 0,
    }
}

#[test]
fn a_dragged_target_never_selects_but_a_still_click_is_kept_for_the_game_to_decide() {
    let mut controls = Controls::default();
    let pos = pos2(100.0, 100.0);
    let mut release = |end, modifiers, selecting| {
        for (pressed, at) in [(true, pos), (false, end)] {
            let input = MapInput {
                selecting,
                ..MapInput::empty()
            };
            controls.map_pointer(camera(), at, pressed, modifiers, input);
        }
        assert!(controls.start.is_none());
        std::mem::take(&mut controls.pending)
    };
    // SC:R has no selection box up for an order's target, however far the mouse moves.
    for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
        assert!(release(pos2(140.0, 150.0), modifiers, Some(false)).is_empty());
    }
    // It has none up for a click the mouse doesn't move during either, which is how the second
    // click of a double-click on a building arrives.
    for selecting in [Some(false), Some(true), None] {
        assert!(matches!(
            release(pos, Modifiers::NONE, selecting).as_slice(),
            [Action::Click(_)]
        ));
    }
    for selecting in [Some(true), None] {
        assert!(matches!(
            release(pos2(140.0, 150.0), Modifiers::NONE, selecting).as_slice(),
            [Action::Box(BoxGesture { adds_to: None, .. })]
        ));
        assert!(matches!(
            release(pos2(140.0, 150.0), Modifiers::SHIFT, selecting).as_slice(),
            [Action::Box(BoxGesture {
                adds_to: Some(_),
                ..
            })]
        ));
    }
}

#[test]
fn a_second_click_or_a_ctrl_click_on_a_building_selects_its_kind_on_screen() {
    let visible = [1, 200, 201, 210, 202];
    let select = |gesture: ClickGesture, native: &[u32], enabled, last: &mut Option<Click>| {
        gesture.select(native, false, enabled, DOUBLE_CLICK, last, kind)
    };
    let alone = Some(vec![201]);
    let group = Some(vec![201, 200, 202]);
    // The first click is the building alone, which also takes it out of a group it leads.
    let mut last = None;
    let first = click(Some(201), false, 0, &visible);
    assert_eq!(select(first, &[201], CASUAL, &mut last), alone);
    let second = click(Some(201), false, 200, &visible);
    assert_eq!(select(second, &[201], CASUAL, &mut last), group);
    // A third click starts over.
    let third = click(Some(201), false, 400, &visible);
    assert_eq!(select(third, &[201], CASUAL, &mut last), alone);
    let ctrl = click(Some(201), true, 5000, &visible);
    assert_eq!(select(ctrl, &[201], CASUAL, &mut None), group);
    for (first, (hit, ms), native, enabled, expected) in [
        // Too late, or after a click on another building.
        (
            Some(201),
            (Some(201), 501),
            vec![201],
            CASUAL,
            alone.clone(),
        ),
        (
            Some(200),
            (Some(201), 200),
            vec![201],
            CASUAL,
            alone.clone(),
        ),
        // Not on a building, or with something else selected, as while an order waits for its
        // target.
        (Some(201), (None, 200), vec![201], CASUAL, None),
        (Some(201), (Some(201), 200), vec![1], CASUAL, None),
        (Some(201), (Some(201), 200), vec![201, 200], CASUAL, None),
        // A lobby without building groups.
        (Some(201), (Some(201), 200), vec![201], 36 << 9, None),
    ] {
        let mut last = None;
        select(
            click(first, false, 0, &visible),
            &native,
            enabled,
            &mut last,
        );
        let second = click(hit, false, ms, &visible);
        assert_eq!(select(second, &native, enabled, &mut last), expected);
    }
    // The only building of its kind in view has nothing to be grouped with.
    let only = click(Some(210), true, 0, &visible);
    assert_eq!(select(only, &[210], CASUAL, &mut None), None);
}

#[test]
fn each_zerg_base_selects_all_tiers_with_the_clicked_base_first() {
    let visible = [210, 211, 212, 213, 200];
    for clicked in 210..=213 {
        let mut tags = click(Some(clicked), true, 0, &visible)
            .select(&[clicked], false, CASUAL, DOUBLE_CLICK, &mut None, kind)
            .unwrap();
        assert_eq!(tags[0], clicked);
        tags.sort_unstable();
        assert_eq!(tags, [210, 211, 212, 213]);
    }
}

#[test]
fn twelve_of_a_kind_grow_past_twelve_only_when_the_game_selected_them() {
    let visible: Vec<u32> = (1..=30).chain(100..=105).collect();
    let native: Vec<u32> = (1..=12).rev().collect();
    let select = |native: &[u32], changed, enabled| {
        click(Some(5), false, 0, &visible).select(
            native,
            changed,
            enabled,
            DOUBLE_CLICK,
            &mut None,
            kind,
        )
    };
    let all = select(&native, true, CASUAL).unwrap();
    assert_eq!(all[..12], native);
    assert_eq!(all[12..], (13..=30).collect::<Vec<_>>());
    assert_eq!(
        select(&native, true, BUILDINGS | (4 << 9)).unwrap().len(),
        16
    );
    // Clicking a target for an order twice in quick succession selects nothing, even with twelve
    // of a kind selected and more of them in view.
    assert_eq!(select(&native, false, CASUAL), None);
    // SC:R's own selection is all there is of anything it had room for.
    assert_eq!(select(&native[..11], true, CASUAL), None);
    assert_eq!(select(&native, true, BUILDINGS), None);
    let mut mixed = native.clone();
    mixed[3] = 100;
    assert_eq!(select(&mixed, true, CASUAL), None);
    assert_eq!(select(&[], true, CASUAL), None);
}

#[test]
fn a_box_adds_the_units_the_game_had_no_room_for() {
    let native: Vec<u32> = (1..=12).rev().collect();
    let found: Vec<u32> = (1..=20).chain(100..=103).chain([200]).collect();
    let select = |enabled| boxed(found.clone(), None).select(&native, true, enabled, is_building);
    let all = select(CASUAL).unwrap();
    assert_eq!(all[..12], native);
    assert_eq!(all[12..], (13..=20).chain(100..=103).collect::<Vec<_>>());
    assert_eq!(select(BUILDINGS | (4 << 9)).unwrap().len(), 16);
    assert_eq!(select(BUILDINGS).unwrap(), native);
}

#[test]
fn a_box_the_game_had_room_for_is_left_as_the_game_selected_it() {
    // Whatever else this side counted as inside the box, SC:R's selection of it is complete.
    for changed in [true, false] {
        assert_eq!(
            boxed(vec![1, 2, 3, 4], None).select(&[1, 2, 3], changed, CASUAL, is_building),
            Some(vec![1, 2, 3])
        );
    }
}

#[test]
fn a_box_that_selects_nothing_keeps_the_group_as_it_is() {
    let native: Vec<u32> = (1..=12).collect();
    // Over empty ground, or over nothing SC:R selects, which leaves its selection as it was.
    for found in [vec![], vec![50, 51]] {
        assert_eq!(
            boxed(found, None).select(&native, false, CASUAL, is_building),
            None
        );
    }
    assert_eq!(
        boxed(vec![1, 2], None).select(&[], true, CASUAL, is_building),
        None
    );
}

#[test]
fn a_box_over_part_of_a_wider_group_selects_that_part() {
    // The box holds exactly the twelve SC:R already had selected, so it sends nothing, but the
    // other eighteen of the group are outside the box.
    let native: Vec<u32> = (1..=12).collect();
    let selected = boxed(native.clone(), None)
        .select(&native, false, CASUAL, is_building)
        .unwrap();
    assert_eq!(selected, native);
    let group: Vec<u32> = (1..=30).collect();
    assert!(!same_units(&selected, &group));
    // Over the whole group again, the group is what it selects.
    let selected = boxed(group.clone(), None)
        .select(&native, false, CASUAL, is_building)
        .unwrap();
    assert!(same_units(&selected, &group));
}

#[test]
fn a_target_dragged_over_units_selects_nothing_when_the_selection_box_cannot_be_read() {
    let native: Vec<u32> = (1..=12).collect();
    let target = |changed| {
        BoxGesture {
            selecting: None,
            ..boxed((1..=20).collect(), None)
        }
        .select(&native, changed, CASUAL, is_building)
    };
    assert_eq!(target(false), None);
    assert_eq!(target(true).unwrap().len(), 20);
}

#[test]
fn a_shift_box_adds_to_the_whole_group() {
    let native: Vec<u32> = (1..=12).collect();
    let group: Vec<u32> = (1..=30).collect();
    // SC:R's twelve slots are full, so it selects nothing more itself.
    let selected = boxed(vec![40, 41, 200], Some(group.clone()))
        .select(&native, false, CASUAL, is_building)
        .unwrap();
    assert_eq!(selected, (1..=30).chain([40, 41]).collect::<Vec<_>>());
    // From a small selection SC:R adds what it has room for, and the rest follow.
    let selected = boxed((3..=20).collect(), Some(vec![1, 2]))
        .select(&native, true, CASUAL, is_building)
        .unwrap();
    assert_eq!(selected, (1..=20).collect::<Vec<_>>());
    // Shift over empty ground changes nothing.
    let selected = boxed(vec![], Some(group.clone()))
        .select(&native, false, CASUAL, is_building)
        .unwrap();
    assert!(same_units(&selected, &group));
    // A selection of another kind is replaced, as SC:R replaces it.
    let selected = boxed((1..=20).collect(), Some(vec![200, 201]))
        .select(&native, true, CASUAL, is_building)
        .unwrap();
    assert_eq!(selected, (1..=20).collect::<Vec<_>>());
}

#[test]
fn a_box_over_buildings_groups_them_where_the_lobby_allows() {
    let found = vec![200, 201, 202, 210];
    let select = |enabled| boxed(found.clone(), None).select(&[201], true, enabled, is_building);
    assert_eq!(select(CASUAL), Some(vec![201, 200, 202, 210]));
    assert_eq!(select(36 << 9), Some(vec![201]));
    let selected = boxed(vec![203], Some(vec![200, 201]))
        .select(&[200], false, CASUAL, is_building)
        .unwrap();
    assert_eq!(selected, [200, 201, 203]);
}

#[test]
fn an_empty_group_leaves_the_order_with_the_game() {
    let stale = Selection {
        tags: vec![1, 2],
        ..Default::default()
    };
    assert_eq!(
        selection_orders(
            &stale,
            MapInput::empty().array,
            &[id::RIGHT_CLICK_EXTENDED],
            std::iter::empty()
        ),
        None
    );
}

#[test]
fn a_group_gets_the_order_while_its_selection_is_in_flight() {
    let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
    let mut slots: [bw::Unit; 4] = unsafe { std::mem::zeroed() };
    for slot in &mut slots {
        slot.flingy.sprite = &raw mut sprite;
        slot.unit_id = unit::MUTALISK.0;
        slot.order = bw_dat::order::ATTACK_UNIT.0;
    }
    let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
    let group = Selection {
        tags: vec![3, 1, 2],
        ..Default::default()
    };
    let command = [id::RIGHT_CLICK_EXTENDED];
    // The simulation still has the selection from before this one.
    let previous = array.get_by_unique_id(4).into_iter().map(|u| *u);
    assert_eq!(
        selection_orders(&group, array, &command, previous).unwrap(),
        [select(&[3, 1, 2]), command.to_vec()]
    );
    let live = group
        .tags
        .iter()
        .map(|&tag| *array.get_by_unique_id(tag).unwrap());
    assert_eq!(
        selection_orders(&group, array, &command, live).unwrap(),
        [command.to_vec()]
    );
    assert!(group.keeps_primary(&[1, 2, 3], array));
    assert!(!group.keeps_primary(&[3], array));
    assert!(!group.keeps_primary(&[1, 2, 3, 4], array));
}
