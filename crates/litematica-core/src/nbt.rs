//! Lecteur/écrivain NBT minimal (big-endian, non compressé).

use std::fmt;

#[derive(Debug)]
pub enum NbtError {
    Eof,
    BadTag(u8),
    TooDeep,
    BadRoot,
    Utf8,
}

impl fmt::Display for NbtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NbtError::Eof => write!(f, "fin de données inattendue"),
            NbtError::BadTag(t) => write!(f, "type de tag NBT inconnu : {t}"),
            NbtError::TooDeep => write!(f, "imbrication NBT trop profonde"),
            NbtError::BadRoot => write!(f, "la racine NBT n'est pas un compound"),
            NbtError::Utf8 => write!(f, "chaîne NBT invalide"),
        }
    }
}

impl std::error::Error for NbtError {}

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    /// (identifiant du type des éléments, éléments)
    List(u8, Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

/// Compound qui conserve l'ordre d'insertion.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Compound(pub Vec<(String, Tag)>);

impl Compound {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn insert(&mut self, key: &str, value: Tag) {
        if let Some(slot) = self.0.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
        } else {
            self.0.push((key.to_string(), value));
        }
    }

    pub fn get(&self, key: &str) -> Option<&Tag> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn iter(&self) -> impl Iterator<Item = &(String, Tag)> {
        self.0.iter()
    }

    pub fn int(&self, key: &str) -> Option<i32> {
        match self.get(key)? {
            Tag::Int(v) => Some(*v),
            Tag::Short(v) => Some(*v as i32),
            Tag::Byte(v) => Some(*v as i32),
            _ => None,
        }
    }

    pub fn long(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Tag::Long(v) => Some(*v),
            Tag::Int(v) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Tag::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn compound(&self, key: &str) -> Option<&Compound> {
        match self.get(key)? {
            Tag::Compound(c) => Some(c),
            _ => None,
        }
    }

    pub fn list(&self, key: &str) -> Option<&[Tag]> {
        match self.get(key)? {
            Tag::List(_, v) => Some(v),
            _ => None,
        }
    }

    pub fn long_array(&self, key: &str) -> Option<&[i64]> {
        match self.get(key)? {
            Tag::LongArray(v) => Some(v),
            _ => None,
        }
    }
}

const MAX_DEPTH: usize = 512;

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], NbtError> {
        let end = self.pos.checked_add(n).ok_or(NbtError::Eof)?;
        if end > self.buf.len() {
            return Err(NbtError::Eof);
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn u8(&mut self) -> Result<u8, NbtError> {
        Ok(self.take(1)?[0])
    }
    fn i16(&mut self) -> Result<i16, NbtError> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, NbtError> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, NbtError> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn string(&mut self) -> Result<String, NbtError> {
        let len = u16::from_be_bytes(self.take(2)?.try_into().unwrap()) as usize;
        let bytes = self.take(len)?;
        // Le NBT utilise du « modified UTF-8 » ; pour l'ASCII et le BMP courant
        // c'est identique à l'UTF-8. Un échec est signalé plutôt que masqué.
        String::from_utf8(bytes.to_vec()).map_err(|_| NbtError::Utf8)
    }

    fn array_len(&mut self, elem_size: usize) -> Result<usize, NbtError> {
        let len = self.i32()?;
        if len < 0 {
            return Ok(0);
        }
        let len = len as usize;
        if len.checked_mul(elem_size).map_or(true, |b| b > self.remaining()) {
            return Err(NbtError::Eof);
        }
        Ok(len)
    }

    fn payload(&mut self, id: u8, depth: usize) -> Result<Tag, NbtError> {
        if depth > MAX_DEPTH {
            return Err(NbtError::TooDeep);
        }
        Ok(match id {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(f32::from_bits(self.i32()? as u32)),
            6 => Tag::Double(f64::from_bits(self.i64()? as u64)),
            7 => {
                let n = self.array_len(1)?;
                Tag::ByteArray(self.take(n)?.iter().map(|b| *b as i8).collect())
            }
            8 => Tag::String(self.string()?),
            9 => {
                let elem = self.u8()?;
                let n = self.i32()?.max(0) as usize;
                // Chaque élément occupe au moins 1 octet sauf pour les listes vides de End.
                if elem != 0 && n > self.remaining() {
                    return Err(NbtError::Eof);
                }
                let mut v = Vec::with_capacity(n.min(1 << 16));
                for _ in 0..n {
                    v.push(self.payload(elem, depth + 1)?);
                }
                Tag::List(elem, v)
            }
            10 => {
                let mut c = Compound::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    let name = self.string()?;
                    let v = self.payload(t, depth + 1)?;
                    c.0.push((name, v));
                }
                Tag::Compound(c)
            }
            11 => {
                let n = self.array_len(4)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(self.i32()?);
                }
                Tag::IntArray(v)
            }
            12 => {
                let n = self.array_len(8)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(self.i64()?);
                }
                Tag::LongArray(v)
            }
            other => return Err(NbtError::BadTag(other)),
        })
    }
}

/// Lit un NBT non compressé dont la racine est un compound nommé.
pub fn read_root(buf: &[u8]) -> Result<(String, Compound), NbtError> {
    let mut r = Reader { buf, pos: 0 };
    let id = r.u8()?;
    if id != 10 {
        return Err(NbtError::BadRoot);
    }
    let name = r.string()?;
    match r.payload(10, 0)? {
        Tag::Compound(c) => Ok((name, c)),
        _ => Err(NbtError::BadRoot),
    }
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn type_id(t: &Tag) -> u8 {
    match t {
        Tag::Byte(_) => 1,
        Tag::Short(_) => 2,
        Tag::Int(_) => 3,
        Tag::Long(_) => 4,
        Tag::Float(_) => 5,
        Tag::Double(_) => 6,
        Tag::ByteArray(_) => 7,
        Tag::String(_) => 8,
        Tag::List(..) => 9,
        Tag::Compound(_) => 10,
        Tag::IntArray(_) => 11,
        Tag::LongArray(_) => 12,
    }
}

fn write_payload(out: &mut Vec<u8>, t: &Tag) {
    match t {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend(v.iter().map(|b| *b as u8));
        }
        Tag::String(s) => write_string(out, s),
        Tag::List(elem, v) => {
            out.push(*elem);
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for e in v {
                write_payload(out, e);
            }
        }
        Tag::Compound(c) => {
            for (k, v) in &c.0 {
                out.push(type_id(v));
                write_string(out, k);
                write_payload(out, v);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}

/// Écrit un NBT non compressé avec un compound racine nommé.
pub fn write_root(name: &str, root: &Compound) -> Vec<u8> {
    let mut out = vec![10];
    write_string(&mut out, name);
    write_payload(&mut out, &Tag::Compound(root.clone()));
    out
}
