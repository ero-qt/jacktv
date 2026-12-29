use crate::hex::sha256_hex;

mod known_text {
    use super::*;

    #[test]
    fn has_known_hash() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
