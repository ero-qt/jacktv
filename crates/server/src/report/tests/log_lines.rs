use crate::report::select_lines;

mod long_log {
    use super::*;

    #[test]
    fn has_last_50_lines_with_text() {
        let lines: String = (1..=60).map(|line| format!("line {line}\n")).collect();
        let log = lines + &"2026-12-30T10:00:00+00:00 jacktv-vpn[7]:   @@@.@@\n".repeat(34);

        let selected = select_lines(&log);

        assert_eq!(selected.lines().count(), 50);
        assert!(selected.starts_with("line 11\n"));
        assert!(selected.ends_with("\nline 60"));
    }
}
