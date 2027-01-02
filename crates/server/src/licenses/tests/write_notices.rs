use std::{fs::File, io};

use crate::licenses::write_notices;

mod available {
    use super::*;

    #[test]
    fn prints_notices() {
        let mut output = Vec::new();

        write_notices("example 1.0.0 (MIT)\n", &mut output).unwrap();

        assert_eq!(output, b"example 1.0.0 (MIT)\n");
    }
}

mod missing {
    use super::*;

    #[test]
    fn returns_error() {
        let mut output = Vec::new();

        let error = write_notices("", &mut output).unwrap_err();

        assert_eq!(
            error.to_string(),
            "this build of jacktv doesn't contain the license notices, only the released programs do"
        );
        assert_eq!(output, b"");
    }
}

mod closed_pipe {
    use super::*;

    #[test]
    fn is_ignored() {
        let (reader, mut writer) = io::pipe().unwrap();
        drop(reader);

        write_notices("example 1.0.0 (MIT)\n", &mut writer).unwrap();
    }
}

mod full_disk {
    use super::*;

    #[test]
    fn returns_error() {
        let mut output = File::options().write(true).open("/dev/full").unwrap();

        let error = write_notices("example 1.0.0 (MIT)\n", &mut output).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    }
}
