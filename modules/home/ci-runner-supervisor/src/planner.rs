use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Jit,
    Legacy,
}

pub fn positive_integer(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('0') && value.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn desired_slot(slot: &str, count: usize) -> bool {
    slot.parse::<usize>().is_ok_and(|slot| slot <= count)
}

pub fn owned_name<'a>(name: &str, listed: &'a str) -> Option<(&'a str, Kind)> {
    if listed == name {
        return Some(("1", Kind::Legacy));
    }
    let suffix = listed.strip_prefix(name)?.strip_prefix('-')?;
    if let Some((slot, nonce)) = suffix.split_once("-jit") {
        if positive_integer(slot)
            && nonce.len() == 8
            && nonce
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Some((slot, Kind::Jit));
        }
    } else if positive_integer(suffix) && suffix != "1" {
        return Some((suffix, Kind::Legacy));
    }
    None
}

pub struct Registration<'a> {
    pub id: u64,
    pub slot: &'a str,
    pub kind: Kind,
    pub busy: bool,
}

pub struct GuestSlot {
    pub running: bool,
    pub present: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Action<'a> {
    Stop(&'a str),
    Delete(u64),
    Start(usize),
    RemoveDir(&'a str),
}

pub fn plan<'a>(
    count: usize,
    registrations: &[Registration<'a>],
    guest: &'a BTreeMap<String, GuestSlot>,
) -> Vec<Action<'a>> {
    let running = |slot: &str| guest.get(slot).is_some_and(|state| state.running);
    let busy: BTreeSet<_> = registrations
        .iter()
        .filter(|registration| registration.busy)
        .map(|registration| registration.slot)
        .collect();
    let named: BTreeSet<_> = registrations
        .iter()
        .map(|registration| registration.slot)
        .collect();
    let mut stops = BTreeSet::new();
    let mut deletes = BTreeSet::new();
    let mut latest_jit = BTreeMap::<_, u64>::new();

    for &Registration { id, slot, kind, .. } in registrations.iter().filter(|entry| !entry.busy) {
        if kind == Kind::Legacy || !desired_slot(slot, count) {
            if running(slot) && !busy.contains(slot) {
                stops.insert(slot);
            }
            deletes.insert(id);
        } else if !running(slot) {
            deletes.insert(id);
        } else if let Some(latest) = latest_jit.insert(slot, id) {
            // Only idle JIT registrations compete for the newest id.
            latest_jit.insert(slot, latest.max(id));
            deletes.insert(latest.min(id));
        }
    }

    let starts = (1..=count).filter(|slot| !running(&slot.to_string()));
    let removals = guest.iter().filter_map(|(slot, state)| {
        (state.present
            && !state.running
            && !desired_slot(slot, count)
            && !named.contains(slot.as_str()))
        .then_some(slot.as_str())
    });
    stops
        .into_iter()
        .map(Action::Stop)
        .chain(deletes.into_iter().map(Action::Delete))
        .chain(starts.map(Action::Start))
        .chain(removals.map(Action::RemoveDir))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Action::*, Kind::*, *};

    fn registration(id: u64, slot: &str, kind: Kind, busy: bool) -> Registration<'_> {
        Registration {
            id,
            slot,
            kind,
            busy,
        }
    }

    fn guest(slots: &[(&str, bool, bool)]) -> BTreeMap<String, GuestSlot> {
        slots
            .iter()
            .map(|&(slot, running, present)| (slot.to_owned(), GuestSlot { running, present }))
            .collect()
    }

    #[test]
    fn ownership_matches_exact_names() {
        for name in [
            "orb-x-1-jit1234567",
            "orb-x-1-jit123456789",
            "orb-x-1-JITabcdef12",
            "orb-x-01-jitabcdef12",
            "orb-x-0-jitabcdef12",
            "orb-x-1-jitABCDEF12",
            "orb-x-02",
            "orb-x-1",
            "orb-x-y-2-jitabcdef12",
            "orb-xy",
            "other-orb-x",
        ] {
            assert_eq!(owned_name("orb-x", name), None, "{name}");
        }
        assert_eq!(owned_name("orb-x", "orb-x"), Some(("1", Legacy)));
        assert_eq!(owned_name("orb-x", "orb-x-2"), Some(("2", Legacy)));
        assert_eq!(owned_name("orb-x", "orb-x-1-jitabcdef12"), Some(("1", Jit)));
        assert_eq!(
            owned_name("orb-x-y", "orb-x-y-2-jitabcdef12"),
            Some(("2", Jit))
        );
    }

    #[test]
    fn busy_registrations_are_left_alone() {
        let registrations = [
            registration(1, "1", Legacy, true),
            registration(2, "2", Jit, true),
        ];
        let slots = guest(&[("1", true, true), ("2", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), []);
    }

    #[test]
    fn busy_jit_vetoes_stop_for_idle_legacy() {
        let registrations = [
            registration(1, "1", Legacy, false),
            registration(2, "1", Jit, true),
        ];
        let slots = guest(&[("1", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), [Delete(1)]);
    }

    #[test]
    fn busy_surplus_jit_vetoes_stop_for_idle_surplus_jit() {
        let registrations = [
            registration(1, "2", Jit, false),
            registration(2, "2", Jit, true),
        ];
        let slots = guest(&[("1", true, true), ("2", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), [Delete(1)]);
    }

    #[test]
    fn legacy_migration_and_jit_replacement_follow_action_order() {
        let registrations = [
            registration(1, "1", Legacy, false),
            registration(2, "2", Jit, false),
            registration(4, "4", Legacy, false),
        ];
        let slots = guest(&[("1", true, true), ("2", false, true), ("4", false, true)]);
        assert_eq!(
            plan(3, &registrations, &slots),
            [
                Stop("1"),
                Delete(1),
                Delete(2),
                Delete(4),
                Start(2),
                Start(3)
            ]
        );
    }

    #[test]
    fn surplus_directory_is_removed_only_on_a_later_registration_free_pass() {
        let registrations = [
            registration(1, "2", Jit, false),
            registration(2, "3", Jit, true),
            registration(3, "4", Jit, false),
        ];
        let slots = guest(&[
            ("1", true, true),
            ("2", true, true),
            ("3", false, true),
            ("4", false, true),
            ("5", false, true),
            ("6", true, true),
            ("7", false, false),
        ]);
        assert_eq!(
            plan(1, &registrations, &slots),
            [Stop("2"), Delete(1), Delete(3), RemoveDir("5")]
        );
        let retired = guest(&[("1", true, true), ("2", false, true)]);
        assert_eq!(plan(1, &[], &retired), [RemoveDir("2")]);
    }

    #[test]
    fn only_newest_idle_jit_is_kept_on_running_slot() {
        let registrations = [
            registration(3, "1", Jit, false),
            registration(4, "1", Jit, true),
            registration(2, "1", Jit, false),
            registration(1, "1", Jit, true),
        ];
        let slots = guest(&[("1", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), [Delete(2)]);
    }
}
