use crate::setup::wait_before_run;

mod failed_runs {
    use super::*;

    #[test]
    fn make_wait_longer() {
        let seconds = [0, 1, 2, 3, 4, 100].map(|runs| wait_before_run(runs).as_secs());

        assert_eq!(seconds, [30, 60, 120, 300, 300, 300]);
    }
}
