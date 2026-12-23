//! 部材を変えたとき、それに合わせて変わる内容を求める。
//! 結果は元の変更と同じ操作として記録するので、1回の取り消しで一緒に戻る。

use crate::build::Items;
use crate::doc::{Body, Change, Data, Id, Item, Room};
use crate::region::{Region, enclosed};
use std::collections::BTreeMap;

/// 部屋の状態
pub const CLOSED: u8 = 0;
/// 壁に囲まれていないため、前の輪郭のまま
pub const OPEN: u8 = 1;
/// ほかの部屋とつながっている
pub const SHARED: u8 = 2;

pub fn follow(data: &Data, changes: &[Change]) -> Items {
    let mut items = rooms(data, changes);
    // 部材がすべてなくなった小屋組は、作り直す情報も消す
    if changes.iter().any(|c| c.after.is_none()) {
        for (id, r) in &data.roofs {
            if r.members.iter().all(|m| !data.elements.contains_key(m)) {
                items.push((*id, None));
            }
        }
    }
    items
}

fn rooms(data: &Data, changes: &[Change]) -> Items {
    if data.rooms.values().all(|r| r.seed.is_none()) {
        return vec![];
    }
    let wall = |i: &Option<Item>| match i {
        Some(Item::Element(e)) => matches!(e.body, Body::Wall { .. } | Body::Curtain { .. }),
        Some(Item::Level(_) | Item::Type(_)) => true,
        _ => false,
    };
    let walls = changes.iter().any(|c| wall(&c.before) || wall(&c.after));
    let mut found: BTreeMap<Id, Vec<(Region, bool)>> = BTreeMap::new();
    let mut items = vec![];
    for (id, room) in &data.rooms {
        let Some(seed) = room.seed else { continue };
        let mine = changes.iter().any(|c| c.id == *id);
        if !walls && !mine && !changes.iter().any(|c| matches!((&c.before, &c.after), (Some(Item::Room(r)), _) | (_, Some(Item::Room(r))) if r.level == room.level)) {
            continue;
        }
        let list = found.entry(room.level).or_insert_with(|| enclosed(data, room.level).into_iter().map(|r| (r, false)).collect());
        let mut next = room.clone();
        match list.iter_mut().find(|r| r.0.contains(seed.into())) {
            Some((r, taken)) => {
                next.note = if *taken { SHARED } else { CLOSED };
                *taken = true;
                (next.outline, next.holes) = (r.outline.clone(), r.holes.clone());
            }
            None => next.note = OPEN,
        }
        if next != *room {
            items.push((*id, Some(Item::Room(next))));
        }
    }
    items
}

/// まだ部屋のない、壁に囲まれた範囲すべてに部屋を作る
pub fn missing_rooms(data: &Data, level: Id) -> Vec<Room> {
    let have: Vec<&Room> = data.rooms.values().filter(|r| r.level == level).collect();
    let mut n = data.rooms.len();
    enclosed(data, level)
        .into_iter()
        .filter(|r| !have.iter().any(|h| r.contains(h.seed.map_or(h.center(), Into::into))))
        .map(|r| {
            n += 1;
            let mut room = Room { level, name: format!("部屋{n}"), outline: r.outline, holes: r.holes, ..Room::default() };
            room.seed = Some(room.center().into());
            room
        })
        .collect()
}
