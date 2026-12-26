/// Keep the current primary across list reordering. If it disappeared or failed,
/// promote a live secondary before retrying a missing collector. The first name
/// is only the tie-breaker, never a permanent owner of VM-wide telemetry.
pub(super) fn primary(
    running: &[String],
    active_role: impl Fn(&str) -> Option<bool>,
) -> Option<&str> {
    running
        .iter()
        .min_by_key(|name| match active_role(name) {
            Some(true) => 0,
            Some(false) => 1,
            None => 2,
        })
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_start_and_idle() {
        assert_eq!(
            primary(&[], |_| panic!("idle must not query anything")),
            None
        );
        let names = ["A".into(), "B".into()];
        assert_eq!(primary(&names, |_| None), Some("A"));
    }

    #[test]
    fn reordering_and_new_distros_do_not_restart_the_primary() {
        let names = ["New".into(), "B".into(), "A".into()];
        let role = |name: &str| match name {
            "A" => Some(true),
            "B" => Some(false),
            _ => None,
        };
        assert_eq!(primary(&names, role), Some("A"));
        assert_eq!(primary(&names[..2], role), Some("B"));
    }

    #[test]
    fn a_failed_first_distro_cannot_starve_a_running_secondary() {
        let names = ["NoExec".into(), "B".into(), "C".into()];
        assert_eq!(
            primary(&names, |name| (name != "NoExec").then_some(false)),
            Some("B")
        );
    }
}
