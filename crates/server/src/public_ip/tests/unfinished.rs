use crate::public_ip::check_unfinished_ip;

mod correct_start {
    use super::*;

    #[test]
    fn is_accepted() {
        for start in ["", "2", "203.", "203.0.113", "203.0.113.", "203.0.113.5"] {
            assert_eq!(check_unfinished_ip(start), Ok(()), "{start}");
        }
    }
}

mod wrong_start {
    use super::*;

    #[test]
    fn is_rejected() {
        for start in ["e", "2001:", "256", "203..", "1.2.3.4.", "10.0.0.5"] {
            assert!(check_unfinished_ip(start).is_err(), "{start}");
        }
    }
}

mod wrong_number {
    use super::*;

    #[test]
    fn is_rejected() {
        for start in ["+1", "01", "203.00", "203.0.113.05"] {
            assert!(check_unfinished_ip(start).is_err(), "{start}");
        }
    }
}
