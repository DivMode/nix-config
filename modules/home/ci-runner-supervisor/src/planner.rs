use std::collections::{BTreeMap, BTreeSet};

pub fn positive_integer(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('0') && value.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn desired_slot(slot: &str, count: usize) -> bool {
    slot.parse::<usize>().is_ok_and(|slot| slot <= count)
}

pub fn owned_name<'a>(name: &str, listed: &'a str) -> Option<&'a str> {
    let suffix = listed.strip_prefix(name)?.strip_prefix('-')?;
    let (slot, nonce) = suffix.split_once("-jit")?;
    (positive_integer(slot)
        && nonce.len() == 8
        && nonce
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
    .then_some(slot)
}

pub struct Registration<'a> {
    pub id: u64,
    pub slot: &'a str,
    pub busy: bool,
    /// Whether GitHub lists exactly the labels this slot registers with now.
    /// An idle registration with other labels (the declaration changed since
    /// it registered) is replaced, so jobs routed by label reach the slots
    /// declared for them.
    pub labels_match: bool,
}

pub struct GuestSlot {
    pub running: bool,
    pub present: bool,
    pub stale: bool,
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
    let stale = |slot: &str| guest.get(slot).is_some_and(|state| state.stale);
    let named: BTreeSet<_> = registrations
        .iter()
        .map(|registration| registration.slot)
        .collect();
    let mut deletes = BTreeSet::new();
    let mut latest_jit = BTreeMap::<_, u64>::new();

    for &Registration {
        id,
        slot,
        labels_match,
        ..
    } in registrations.iter().filter(|entry| !entry.busy)
    {
        if !desired_slot(slot, count) || !running(slot) || stale(slot) || !labels_match {
            deletes.insert(id);
        } else if let Some(latest) = latest_jit.insert(slot, id) {
            // Only idle JIT registrations compete for the newest id.
            latest_jit.insert(slot, latest.max(id));
            deletes.insert(latest.min(id));
        }
    }

    let mut stops = Vec::new();
    let mut removals = Vec::new();
    for (slot, state) in guest {
        if named.contains(slot.as_str()) {
            continue;
        }
        // No registration names this slot, so GitHub cannot assign it a job.
        // A listener can outlive its registration (actions/runner#4617), and
        // it would then hold a declared slot forever: stop it, and the slot
        // is refilled once its unit is inactive.
        if state.running {
            stops.push(Action::Stop(slot));
        } else if state.present && !desired_slot(slot, count) {
            removals.push(Action::RemoveDir(slot));
        }
    }

    let starts = (1..=count).filter(|slot| !running(&slot.to_string()));
    stops
        .into_iter()
        .chain(deletes.into_iter().map(Action::Delete))
        .chain(starts.map(Action::Start))
        .chain(removals)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Action::*, *};

    fn registration(id: u64, slot: &str, busy: bool) -> Registration<'_> {
        Registration {
            id,
            slot,
            busy,
            labels_match: true,
        }
    }

    fn guest(slots: &[(&str, bool, bool)]) -> BTreeMap<String, GuestSlot> {
        slots
            .iter()
            .map(|&(slot, running, present)| {
                (
                    slot.to_owned(),
                    GuestSlot {
                        running,
                        present,
                        stale: false,
                    },
                )
            })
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
            "orb-x",
            "orb-x-2",
            "orb-x-1",
            "orb-x-y-2-jitabcdef12",
            "orb-xy",
            "other-orb-x",
        ] {
            assert_eq!(owned_name("orb-x", name), None, "{name}");
        }
        assert_eq!(owned_name("orb-x", "orb-x-1-jitabcdef12"), Some("1"));
        assert_eq!(owned_name("orb-x-y", "orb-x-y-2-jitabcdef12"), Some("2"));
    }

    #[test]
    fn busy_registrations_are_left_alone() {
        let registrations = [registration(1, "1", true), registration(2, "2", true)];
        let slots = guest(&[("1", true, true), ("2", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), []);
    }

    #[test]
    fn stale_registration_is_deleted_only_when_idle() {
        let mut slots = guest(&[("1", true, true)]);
        slots.get_mut("1").unwrap().stale = true;

        assert_eq!(plan(1, &[registration(1, "1", false)], &slots), [Delete(1)]);
        assert_eq!(plan(1, &[registration(1, "1", true)], &slots), []);
        assert_eq!(plan(1, &[], &slots), [Stop("1")]);
    }

    #[test]
    fn registration_with_other_labels_is_replaced_only_when_idle() {
        let slots = guest(&[("1", true, true)]);
        let drifted = |busy| Registration {
            labels_match: false,
            ..registration(1, "1", busy)
        };

        assert_eq!(plan(1, &[drifted(false)], &slots), [Delete(1)]);
        assert_eq!(plan(1, &[drifted(true)], &slots), []);
        assert_eq!(plan(1, &[registration(1, "1", false)], &slots), []);
    }

    #[test]
    fn idle_surplus_registration_is_deleted_without_stopping_its_unit() {
        let registrations = [registration(100, "1", false), registration(1, "2", false)];
        let slots = guest(&[("1", true, true), ("2", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), [Delete(1)]);
    }

    #[test]
    fn running_slot_without_a_registration_is_stopped() {
        let registrations = [registration(100, "1", false)];
        let slots = guest(&[("1", true, true), ("2", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), [Stop("2")]);
    }

    #[test]
    fn declared_slot_whose_listener_lost_its_registration_is_stopped_then_refilled() {
        let ghost = guest(&[("1", true, true)]);
        assert_eq!(plan(1, &[], &ghost), [Stop("1")]);
        let stopped = guest(&[("1", false, true)]);
        assert_eq!(plan(1, &[], &stopped), [Start(1)]);
    }

    #[test]
    fn idle_surplus_registration_can_be_deleted_beside_a_busy_one() {
        let registrations = [
            registration(100, "1", false),
            registration(1, "2", false),
            registration(2, "2", true),
        ];
        let slots = guest(&[("1", true, true), ("2", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), [Delete(1)]);
    }

    #[test]
    fn inactive_and_absent_desired_slots_are_refilled_after_deleting_stale_registrations() {
        let registrations = [registration(100, "1", false), registration(2, "2", false)];
        let slots = guest(&[("1", true, true), ("2", false, true)]);
        assert_eq!(
            plan(3, &registrations, &slots),
            [Delete(2), Start(2), Start(3)]
        );
    }

    #[test]
    fn surplus_directory_is_removed_only_on_a_later_registration_free_pass() {
        let registrations = [
            registration(100, "1", false),
            registration(1, "2", false),
            registration(2, "3", true),
            registration(3, "4", false),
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
            [Stop("6"), Delete(1), Delete(3), RemoveDir("5")]
        );
        let kept = [registration(100, "1", false)];
        let retired = guest(&[("1", true, true), ("2", false, true)]);
        assert_eq!(plan(1, &kept, &retired), [RemoveDir("2")]);
    }

    #[test]
    fn only_newest_idle_jit_is_kept_on_running_slot() {
        let registrations = [
            registration(3, "1", false),
            registration(4, "1", true),
            registration(2, "1", false),
            registration(1, "1", true),
        ];
        let slots = guest(&[("1", true, true)]);
        assert_eq!(plan(1, &registrations, &slots), [Delete(2)]);
    }
}
