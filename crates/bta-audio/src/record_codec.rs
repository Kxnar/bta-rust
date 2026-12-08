//! Read the legacy MUS container used by the locally installed record files.

use std::{io, path::Path};

pub(super) fn is_mus(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "mus")
}

pub(super) fn read_compressed(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = std::fs::read(path)?;
    if is_mus(path) {
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "MUS stream has no UTF-8 filename",
                )
            })?;
        decode_in_place(filename, &mut bytes);
    }
    Ok(bytes)
}

fn decode_in_place(filename: &str, bytes: &mut [u8]) {
    let mut key = filename.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    });
    for encoded in bytes {
        let plain = *encoded ^ ((key >> 8) as u8);
        *encoded = plain;
        key = key
            .wrapping_mul(498_729_871)
            .wrapping_add(i32::from(plain as i8).wrapping_mul(85_731));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mus_filename_key_and_signed_byte_feedback() {
        let mut bytes = [0xda, 0xa6, 0x17, 0x0c, 0x5d, 0x4f];
        decode_in_place("x.mus", &mut bytes);
        assert_eq!(bytes, [0x4f, 0x67, 0x67, 0x53, 0x80, 0xff]);
    }
}
