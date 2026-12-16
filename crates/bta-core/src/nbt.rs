//! Named Binary Tag with BTA's little-endian numeric array payloads.
use flate2::{
    Compress, Compression, FlushCompress, Status,
    read::{GzDecoder, ZlibDecoder},
    write::GzEncoder,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::Path,
};

pub type Compound = BTreeMap<String, NbtTag>;
mod snbt;
pub use snbt::parse_snbt_compound;
#[derive(Clone, Debug, PartialEq)]
pub enum NbtTag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List { elem_tag: u8, items: Vec<NbtTag> },
    Compound(Compound),
    ShortArray(Vec<i16>),
    DoubleArray(Vec<f64>),
    LongArray(Vec<i64>),
}
macro_rules! scalar_getters {
    ($(($name:ident,$variant:ident,$ty:ty)),*) => {$(
        pub fn $name(&self,key:&str)->Option<$ty>{match self.get(key)?{Self::$variant(v)=>Some(*v),_=>None}}
    )*}
}
macro_rules! ref_getters {
    ($(($name:ident,$variant:ident,$ty:ty)),*) => {$(
        pub fn $name(&self,key:&str)->Option<&$ty>{match self.get(key)?{Self::$variant(v)=>Some(v),_=>None}}
    )*}
}
impl NbtTag {
    pub(crate) fn id(&self) -> u8 {
        match self {
            Self::End => 0,
            Self::Byte(_) => 1,
            Self::Short(_) => 2,
            Self::Int(_) => 3,
            Self::Long(_) => 4,
            Self::Float(_) => 5,
            Self::Double(_) => 6,
            Self::ByteArray(_) => 7,
            Self::String(_) => 8,
            Self::List { .. } => 9,
            Self::Compound(_) => 10,
            Self::ShortArray(_) => 11,
            Self::DoubleArray(_) => 12,
            Self::LongArray(_) => 13,
        }
    }
    pub fn as_compound(&self) -> Option<&Compound> {
        if let Self::Compound(c) = self {
            Some(c)
        } else {
            None
        }
    }
    /// Keep compound fields whose list types can be written as binary NBT.
    pub fn retain_serializable_lists(&mut self) -> bool {
        match self {
            Self::List { elem_tag, items } => {
                items.iter().all(|item| item.id() == *elem_tag)
                    && items.iter_mut().all(Self::retain_serializable_lists)
            }
            Self::Compound(fields) => {
                fields.retain(|_, field| field.retain_serializable_lists());
                true
            }
            _ => true,
        }
    }
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_compound()?.get(key)
    }
    pub fn get_list(&self, key: &str) -> Option<&[Self]> {
        if let Self::List { items, .. } = self.get(key)? {
            Some(items)
        } else {
            None
        }
    }
    scalar_getters!(
        (get_byte, Byte, i8),
        (get_short, Short, i16),
        (get_int, Int, i32),
        (get_long, Long, i64),
        (get_float, Float, f32),
        (get_double, Double, f64)
    );
    ref_getters!(
        (get_string, String, str),
        (get_compound, Compound, Compound),
        (get_byte_array, ByteArray, [u8]),
        (get_short_array, ShortArray, [i16]),
        (get_double_array, DoubleArray, [f64]),
        (get_long_array, LongArray, [i64])
    );
    pub fn compound<const N: usize>(pairs: [(&str, Self); N]) -> Self {
        Self::Compound(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }
}
pub(crate) fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
fn bytes<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn read_string(r: &mut impl Read) -> io::Result<String> {
    let mut buf = vec![0; u16::from_be_bytes(bytes(r)?) as usize];
    r.read_exact(&mut buf)?;
    let mut units = Vec::new();
    let mut iter = buf.into_iter();
    while let Some(b) = iter.next() {
        let mut cont = || {
            iter.next()
                .filter(|v| v & 0xc0 == 0x80)
                .map(|v| u16::from(v & 63))
                .ok_or_else(|| invalid("invalid modified UTF-8 continuation"))
        };
        units.push(match b {
            0..=127 => u16::from(b),
            0xc0..=0xdf => (u16::from(b & 31) << 6) | cont()?,
            0xe0..=0xef => (u16::from(b & 15) << 12) | (cont()? << 6) | cont()?,
            _ => return Err(invalid("invalid modified UTF-8 lead byte")),
        });
    }
    String::from_utf16(&units).map_err(|_| invalid("unpaired UTF-16 surrogate"))
}
pub(crate) fn write_string(w: &mut impl Write, s: &str) -> io::Result<()> {
    if s.bytes().all(|b| (1..=127).contains(&b)) {
        let len = u16::try_from(s.len()).map_err(|_| invalid("NBT string exceeds 65535 bytes"))?;
        w.write_all(&len.to_be_bytes())?;
        return w.write_all(s.as_bytes());
    }
    let mut b = Vec::with_capacity(s.len());
    for u in s.encode_utf16() {
        match u {
            1..=127 => b.push(u as u8),
            0..=2047 => b.extend([(0xc0 | (u >> 6)) as u8, 0x80 | (u as u8 & 63)]),
            _ => b.extend([
                (0xe0 | (u >> 12)) as u8,
                0x80 | ((u >> 6) as u8 & 63),
                0x80 | (u as u8 & 63),
            ]),
        }
    }
    w.write_all(
        &u16::try_from(b.len())
            .map_err(|_| invalid("NBT string exceeds 65535 bytes"))?
            .to_be_bytes(),
    )?;
    w.write_all(&b)
}
fn count(r: &mut impl Read) -> io::Result<usize> {
    usize::try_from(i32::from_be_bytes(bytes(r)?)).map_err(|_| invalid("negative NBT length"))
}
fn read_array<T, const N: usize>(
    r: &mut impl Read,
    element: impl Fn([u8; N]) -> T,
) -> io::Result<Vec<T>> {
    let n = count(r)?;
    let mut values = Vec::with_capacity(n.min(4096));
    for _ in 0..n {
        values.push(element(bytes(r)?));
    }
    Ok(values)
}
fn payload(r: &mut impl Read, id: u8, depth: usize) -> io::Result<NbtTag> {
    use NbtTag::*;
    if depth > 256 {
        return Err(invalid("NBT nesting exceeds 256"));
    }
    Ok(match id {
        0 => End,
        1 => Byte(bytes::<1>(r)?[0] as i8),
        2 => Short(i16::from_be_bytes(bytes(r)?)),
        3 => Int(i32::from_be_bytes(bytes(r)?)),
        4 => Long(i64::from_be_bytes(bytes(r)?)),
        5 => Float(f32::from_be_bytes(bytes(r)?)),
        6 => Double(f64::from_be_bytes(bytes(r)?)),
        7 => {
            let n = count(r)?;
            let mut b = Vec::new();
            r.take(n as u64).read_to_end(&mut b)?;
            if b.len() != n {
                return Err(invalid("truncated byte array"));
            }
            ByteArray(b)
        }
        8 => String(read_string(r)?),
        9 => {
            let elem_tag = bytes::<1>(r)?[0];
            let n = count(r)?;
            if elem_tag > 13 || (elem_tag == 0 && n != 0) {
                return Err(invalid("invalid NBT list type"));
            }
            let mut items = Vec::with_capacity(n.min(256));
            for _ in 0..n {
                items.push(payload(r, elem_tag, depth + 1)?)
            }
            List { elem_tag, items }
        }
        10 => {
            let mut c = BTreeMap::new();
            loop {
                let kind = bytes::<1>(r)?[0];
                if kind == 0 {
                    break;
                }
                let key = read_string(r)?;
                c.insert(key, payload(r, kind, depth + 1)?);
            }
            Compound(c)
        }
        11 => ShortArray(read_array(r, i16::from_le_bytes)?),
        12 => DoubleArray(read_array(r, f64::from_le_bytes)?),
        13 => LongArray(read_array(r, i64::from_le_bytes)?),
        _ => return Err(invalid("unknown NBT tag")),
    })
}
pub fn read_named_root(mut r: impl Read) -> io::Result<(String, NbtTag)> {
    let id = bytes::<1>(&mut r)?[0];
    let name = if id == 0 {
        String::new()
    } else {
        read_string(&mut r)?
    };
    Ok((name, payload(&mut r, id, 0)?))
}
pub(crate) fn write_length(w: &mut impl Write, n: usize) -> io::Result<()> {
    w.write_all(
        &i32::try_from(n)
            .map_err(|_| invalid("NBT array too long"))?
            .to_be_bytes(),
    )
}
pub(crate) fn write_payload(w: &mut impl Write, t: &NbtTag, depth: usize) -> io::Result<()> {
    use NbtTag::*;
    if depth > 256 {
        return Err(invalid("NBT nesting exceeds 256"));
    }
    match t {
        End => (),
        Byte(v) => w.write_all(&[*v as u8])?,
        Short(v) => w.write_all(&v.to_be_bytes())?,
        Int(v) => w.write_all(&v.to_be_bytes())?,
        Long(v) => w.write_all(&v.to_be_bytes())?,
        Float(v) => w.write_all(&(if v.is_nan() { f32::NAN } else { *v }).to_be_bytes())?,
        Double(v) => w.write_all(&(if v.is_nan() { f64::NAN } else { *v }).to_be_bytes())?,
        ByteArray(b) => {
            write_length(w, b.len())?;
            w.write_all(b)?
        }
        String(s) => write_string(w, s)?,
        List { elem_tag, items } => {
            if *elem_tag > 13 || items.iter().any(|t| t.id() != *elem_tag || *elem_tag == 0) {
                return Err(invalid("invalid NBT list type"));
            }
            w.write_all(&[*elem_tag])?;
            write_length(w, items.len())?;
            for t in items {
                write_payload(w, t, depth + 1)?
            }
        }
        Compound(c) => {
            for (name, t) in c {
                if t.id() == 0 {
                    return Err(invalid("named End tag"));
                }
                w.write_all(&[t.id()])?;
                write_string(w, name)?;
                write_payload(w, t, depth + 1)?
            }
            w.write_all(&[0])?
        }
        ShortArray(v) => {
            write_length(w, v.len())?;
            for n in v {
                w.write_all(&n.to_le_bytes())?
            }
        }
        DoubleArray(v) => {
            write_length(w, v.len())?;
            for n in v {
                w.write_all(&n.to_le_bytes())?
            }
        }
        LongArray(v) => {
            write_length(w, v.len())?;
            for n in v {
                w.write_all(&n.to_le_bytes())?
            }
        }
    }
    Ok(())
}
pub fn write_named_root(mut w: impl Write, name: &str, t: &NbtTag) -> io::Result<()> {
    w.write_all(&[t.id()])?;
    if t.id() != 0 {
        write_string(&mut w, name)?
    }
    write_payload(&mut w, t, 0)
}
pub(crate) fn read_compressed(reader: impl Read) -> io::Result<(String, NbtTag)> {
    let mut reader = BufReader::new(reader);
    let root = read_named_root(&mut reader)?;
    // Read through the trailer so checksum failures reach the caller.
    io::copy(&mut reader, &mut io::sink())?;
    Ok(root)
}
pub fn read_gzip_bytes(bytes: &[u8]) -> io::Result<(String, NbtTag)> {
    read_compressed(GzDecoder::new(bytes))
}
pub fn read_gzip_file(path: impl AsRef<Path>) -> io::Result<(String, NbtTag)> {
    read_compressed(GzDecoder::new(File::open(path)?))
}
pub fn write_gzip_file(path: impl AsRef<Path>, name: &str, t: &NbtTag) -> io::Result<()> {
    let mut raw = Vec::with_capacity(2048);
    write_named_root(&mut raw, name, t)?;
    let mut gz = GzEncoder::new(Vec::with_capacity(raw.len() / 2 + 64), Compression::fast());
    gz.write_all(&raw)?;
    let compressed = gz.finish()?;
    fs::write(path, compressed)
}
pub(crate) fn read_zlib_bytes(b: &[u8]) -> io::Result<(String, NbtTag)> {
    read_compressed(ZlibDecoder::new(b))
}
thread_local! {
    static ZLIB_COMPRESSOR: RefCell<Compress> =
        RefCell::new(Compress::new(Compression::fast(), true));
}
pub(crate) fn compress_zlib_fast(raw: &[u8]) -> io::Result<Vec<u8>> {
    ZLIB_COMPRESSOR.with(|cell| {
        let mut compress = cell.borrow_mut();
        compress.reset();
        let mut out = Vec::with_capacity((raw.len() / 5 + 64).max(256));
        loop {
            let consumed = compress.total_in() as usize;
            if out.capacity() - out.len() < 64 {
                out.reserve(out.capacity().max(4096));
            }
            let status = compress
                .compress_vec(&raw[consumed..], &mut out, FlushCompress::Finish)
                .map_err(io::Error::other)?;
            match status {
                Status::StreamEnd => return Ok(out),
                Status::Ok => {}
                Status::BufError => out.reserve(out.len().max(4096)),
            }
        }
    })
}
pub(crate) fn write_zlib_bytes(name: &str, t: &NbtTag) -> io::Result<Vec<u8>> {
    let mut raw = Vec::with_capacity(64 * 1024);
    write_named_root(&mut raw, name, t)?;
    compress_zlib_fast(&raw)
}
