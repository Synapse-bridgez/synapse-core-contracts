// NOTE: This file is provided as context only; the change below updates
// `validate_tags` to reject non-printable-ASCII tag bytes.
//
// Inside `validate_tags`, for each tag, before the existing duplicate/count
// checks, add:
//
//     if tag.bytes().any(|b| !(0x20..=0x7E).contains(&b)) {
//         return Err(ContractError::InvalidTagCharacter);
//     }
//
// This rejects any byte outside printable ASCII (0x20-0x7E), including
// control characters and non-ASCII UTF-8 bytes, while leaving the existing
// duplicate-tag and MAX_TAGS_PER_TRANSACTION count-limit behaviour untouched.
//
// Unit tests to add:
// - ASCII tags pass validation.
// - Non-ASCII tags (e.g. "caf\u{e9}") return InvalidTagCharacter.
// - Control characters (e.g. "a\nb", "a\0b") return InvalidTagCharacter.
