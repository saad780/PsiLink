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

fn camera(wide: bool) -> Projection {
    Projection {
        view: MapView {
            left: 0,
            top: 0,
            width: 853,
            height: 480,
        },
        width: 853.0,
        wide,
    }
}

#[test]
fn targeting_an_attack_never_selects_even_with_mouse_motion() {
    let mut controls = Controls::default();
    let pos = pos2(100.0, 100.0);
    for end in [pos, pos2(140.0, 150.0)] {
        for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
            for (pressed, at) in [(true, pos), (false, end)] {
                let input = MapInput {
                    selecting: Some(false),
                    ..MapInput::empty()
                };
                controls.map_pointer(camera(true), at, pressed, modifiers, input);
            }
            assert!(controls.start.is_none());
            assert!(controls.pending.is_empty());
        }
    }
}

#[test]
fn a_plain_click_can_catch_a_moving_attacker_without_overriding_a_release_hit() {
    let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
    let mut slots: [bw::Unit; 2] = unsafe { std::mem::zeroed() };
    slots[0].unit_id = unit::MUTALISK.0;
    slots[1].unit_id = unit::MARINE.0;
    for slot in &mut slots {
        slot.flingy.sprite = &raw mut sprite;
        slot.order = bw_dat::order::ATTACK_MOVE.0;
    }
    let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
    let pos = pos2(100.0, 100.0);
    let mut controls = Controls::default();
    for (pressed_tag, other) in [(1, 2), (2, 1)] {
        let target = array.get_by_unique_id(pressed_tag);
        for (selecting, release_hit) in [
            (false, None),
            (true, array.get_by_unique_id(other)),
            (true, None),
        ] {
            let press = MapInput {
                array,
                hit: target,
                ..MapInput::empty()
            };
            controls.map_pointer(camera(false), pos, true, Modifiers::NONE, press);
            let release = MapInput {
                array,
                hit: release_hit,
                selecting: Some(selecting),
                ..MapInput::empty()
            };
            controls.map_pointer(camera(false), pos, false, Modifiers::NONE, release);
            let action = controls.pending.pop();
            if !selecting {
                assert!(action.is_none());
            } else {
                let Some(Action::Click(click)) = action else {
                    panic!("missing click")
                };
                let expected = if release_hit.is_some() {
                    other
                } else {
                    pressed_tag
                };
                assert_eq!(click.hit, Some(expected));
                assert_eq!(
                    click.select(array, 0, &[None; 12], &[], 0, &mut None),
                    Some(vec![expected])
                );
            }
        }
    }
}

#[test]
fn only_a_confirmed_drag_recovers_a_missed_small_group() {
    let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
    let mut slots: [bw::Unit; 3] = unsafe { std::mem::zeroed() };
    for slot in &mut slots {
        slot.flingy.sprite = &raw mut sprite;
        slot.unit_id = unit::MUTALISK.0;
        slot.order = bw_dat::order::ATTACK_UNIT.0;
    }
    let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
    let mut client = [None; 12];
    client[0] = array.get_by_unique_id(1);
    let drag = |before: Option<Vec<u32>>| DragSelection {
        confirmed: before.is_some(),
        before: before.unwrap_or_else(|| vec![1]),
        found: vec![2, 3],
        saved: None,
        wide: false,
    };
    let enabled = 36 << 9;
    assert_eq!(
        drag(Some(vec![1])).select(array, 0, &client, &[1], enabled),
        Some(vec![2, 3])
    );
    for wide in [false, true] {
        let unconfirmed = DragSelection { wide, ..drag(None) };
        assert_eq!(unconfirmed.select(array, 0, &client, &[1], enabled), None);
    }
    assert_eq!(
        drag(Some(vec![1])).select(array, 0, &client, &[1], BUILDINGS),
        None
    );
    // A unit in the old group died and its slot is now occupied by another attacker.
    slots[2].minor_unique_index = 1;
    let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
    assert_eq!(
        drag(Some(vec![1, 3])).select(array, 0, &client, &[1], enabled),
        Some(vec![2])
    );
}

#[test]
fn a_drag_keeps_attackers_that_move_before_the_next_input() {
    let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
    let mut slots: [bw::Unit; 16] = unsafe { std::mem::zeroed() };
    let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
    for (i, slot) in slots.iter_mut().enumerate() {
        slot.flingy.sprite = &raw mut sprite;
        slot.flingy.position = bw::Point { x: 110, y: 120 };
        if i < 15 {
            slot.flingy.next = unsafe { array.ptr().add(i + 1).cast() };
        }
        slot.unit_id = if i % 2 == 0 {
            unit::MUTALISK.0
        } else {
            unit::MARINE.0
        };
        slot.order = bw_dat::order::ATTACK_UNIT.0;
    }
    slots[15].player = 1;
    let mut controls = Controls::default();
    for wide in [false, true] {
        let projection = camera(wide);
        for (pressed, pos) in [(true, pos2(100.0, 100.0)), (false, pos2(130.0, 130.0))] {
            let input = MapInput {
                array,
                // SC:R also hit the leading unit's artwork outside the collision bounds.
                units: bw::unit::UnitIterator::new(array.get_by_unique_id(2)),
                ..MapInput::empty()
            };
            controls.map_pointer(projection, pos, pressed, Modifiers::NONE, input);
        }
        let Some(Action::Box(drag)) = controls.pending.pop() else {
            panic!("missing drag")
        };
        assert_eq!(drag.found, (2..=15).collect::<Vec<_>>());
        slots[12].flingy.position.x = 160;
        slots[13].flingy.position.y = 165;
        slots[14].minor_unique_index = 1;
        let client = std::array::from_fn(|i| array.get_by_unique_id(i as u32 + 1));
        let primary: Vec<_> = (1..=12).collect();
        let tags = drag.select(array, 0, &client, &primary, 36 << 9).unwrap();
        assert_eq!(tags, (1..=14).collect::<Vec<_>>());
        let selection = Selection {
            tags,
            ..Default::default()
        };
        assert!(selection.keeps_primary(&primary, array));
        assert!(!selection.keeps_primary(&[2], array));
        let attack = [id::TARGETED_ORDER_EXTENDED];
        let packets = selection_orders(
            &selection,
            array,
            &attack,
            client.iter().flatten().map(|u| **u),
        )
        .unwrap();
        assert_eq!(
            packets,
            [
                attack.to_vec(),
                select(&[13, 14]),
                attack.to_vec(),
                select(&primary)
            ]
        );
        slots[0].minor_unique_index = 1;
        assert!(selection.keeps_primary(&primary[1..], array));
        slots[0].minor_unique_index = 0;
        slots[12].flingy.position.x = 110;
        slots[13].flingy.position.y = 120;
        slots[14].minor_unique_index = 0;
    }
}

#[test]
fn a_fresh_box_can_select_only_part_of_an_extended_group() {
    assert_eq!(
        box_selection(vec![], &[3], &[1, 2, 3], false, true, 12),
        Some(vec![3])
    );
    let current: Vec<_> = (1..=24).collect();
    for wide in [false, true] {
        for n in [1, 8, 12, 16] {
            let found = &current[..n];
            assert_eq!(
                box_selection(vec![], found, &current, false, wide, 48),
                Some(found.to_vec())
            );
            assert_eq!(
                box_selection(current.clone(), found, &current, false, wide, 48),
                None
            );
        }
    }
}

#[test]
fn a_shift_drag_can_add_one_attacker_to_a_full_native_group() {
    let current: Vec<_> = (1..=12).collect();
    let selected = box_selection(current.clone(), &[13], &current, false, false, 48);
    assert_eq!(selected, Some((1..=13).collect()));
}

#[test]
fn attackers_at_ultrawide_edges_receive_each_order_to_the_center() {
    for (width, height) in [(3440.0, 714), (5120.0, 480)] {
        let projection = Projection {
            view: MapView {
                left: 800,
                top: 400,
                width: 1706,
                height,
            },
            width,
            wide: true,
        };
        let center = projection.map_point(pos2(width / 2.0, 720.0));
        for (x, dx) in [(0.0, -32), (width - 2.0, 32)] {
            let pos = pos2(x, 720.0);
            let map = projection.map_point(pos);
            for kind in [unit::MARINE, unit::MUTALISK] {
                let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
                let mut slots: [bw::Unit; 15] = unsafe { std::mem::zeroed() };
                let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
                for (i, slot) in slots.iter_mut().enumerate() {
                    slot.flingy.sprite = &raw mut sprite;
                    slot.unit_id = kind.0;
                    slot.order = bw_dat::order::ATTACK_UNIT.0;
                    slot.flingy.position = bw::Point {
                        x: map.x as i16,
                        y: map.y as i16,
                    };
                    if i + 1 < array.len() {
                        slot.flingy.next = unsafe { array.ptr().add(i + 1).cast() };
                    }
                }
                let enabled = 36 << 9;
                let mut controls = Controls {
                    enabled,
                    ..Default::default()
                };
                for pressed in [true, false] {
                    let hit = array.get_by_unique_id(1);
                    let input = MapInput {
                        array,
                        hit,
                        units: bw::unit::UnitIterator::new(hit),
                        ..MapInput::empty()
                    };
                    controls.map_pointer(projection, pos, pressed, Modifiers::CTRL, input);
                }
                let Some(Action::Click(click)) = controls.pending.pop() else {
                    panic!("missing click")
                };
                for slot in &mut slots {
                    slot.flingy.position.x += dx;
                    assert!(!projection.view.contains(&slot.flingy.position));
                }
                // The last member changed ownership between release and the next command.
                slots[14].player = 1;
                let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
                let client = std::array::from_fn(|i| array.get_by_unique_id(i as u32 + 1));
                let primary: Vec<_> = (1..=12).collect();
                let tags = click
                    .select(array, 0, &client, &primary, enabled, &mut None)
                    .unwrap();
                assert_eq!(tags, (1..=14).collect::<Vec<_>>());
                let selection = Selection {
                    tags,
                    ..Default::default()
                };
                for op in [
                    id::RIGHT_CLICK_EXTENDED,
                    id::TARGETED_ORDER_EXTENDED,
                    id::RIGHT_CLICK_EXTENDED,
                ] {
                    let mut command = vec![op];
                    command.extend_from_slice(&(center.x as u16).to_le_bytes());
                    command.extend_from_slice(&(center.y as u16).to_le_bytes());
                    command.extend_from_slice(&0u32.to_le_bytes());
                    command.extend_from_slice(&unit::NONE.0.to_le_bytes());
                    if op == id::TARGETED_ORDER_EXTENDED {
                        command.push(bw_dat::order::ATTACK_MOVE.0);
                    }
                    command.push(0);
                    let packets = selection_orders(
                        &selection,
                        array,
                        &command,
                        client.iter().flatten().map(|u| **u),
                    )
                    .unwrap();
                    assert_eq!(
                        packets,
                        [
                            command.clone(),
                            select(&[13, 14]),
                            command,
                            select(&primary)
                        ]
                    );
                }
            }
        }
    }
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
fn a_clipped_group_gets_the_order_while_its_selection_is_in_flight() {
    let mut sprite: bw::Sprite = unsafe { std::mem::zeroed() };
    let mut slots: [bw::Unit; 4] = unsafe { std::mem::zeroed() };
    for slot in &mut slots {
        slot.flingy.sprite = &raw mut sprite;
        slot.unit_id = unit::MUTALISK.0;
        slot.order = bw_dat::order::ATTACK_UNIT.0;
    }
    let array = unsafe { UnitArray::new(slots.as_mut_ptr(), slots.len()) };
    let mut client = [None; 12];
    client[0] = array.get_by_unique_id(3);
    client[1] = array.get_by_unique_id(1);
    let primary = [3, 1];
    let click = |ctrl: bool| ClickSelection {
        pos: pos2(1.0, 200.0),
        time: Instant::now(),
        hit: Some(3),
        before: vec![4],
        plain: !ctrl,
        ctrl,
        wide: true,
        candidates: vec![(1, false), (2, false), (3, true)],
    };
    // A missed click can pick one member out of the group or select
    // the visible stack when the game had nothing selected at all.
    let mut single = click(false);
    single.before = primary.to_vec();
    assert_eq!(
        single.select(array, 0, &client, &primary, 0, &mut None),
        Some(vec![3])
    );
    let mut missed = click(true);
    missed.before.clear();
    assert_eq!(
        missed.select(array, 0, &[None; 12], &[], 0, &mut None),
        Some(vec![3, 1, 2])
    );
    let mut last = None;
    assert_eq!(
        click(false).select(array, 0, &client, &primary, 0, &mut last),
        None
    );
    let tags = click(false)
        .select(array, 0, &client, &primary, 0, &mut last)
        .unwrap();
    assert_eq!(tags, [3, 1, 2]);
    assert_eq!(
        click(true).select(array, 0, &client, &primary, 0, &mut None),
        Some(tags.clone())
    );
    let group = Selection {
        tags,
        ..Default::default()
    };
    let command = [id::RIGHT_CLICK_EXTENDED];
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
