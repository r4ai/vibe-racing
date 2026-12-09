//! C struct layouts read straight from the bytes a game shares.
//!
//! A game's shared memory or UDP packet is declared once, field by field in
//! the order of its C struct, with [`Def`]s. [`Layout::new`] places the
//! fields by the C rules for a given `#pragma pack`, so the table is the only
//! place that knows the order. The same table then:
//!
//! - reads values by path, `mWheels[2].mPressure` ([`View`]),
//! - passes every field on under the game's own name ([`View::channels`]),
//! - writes test images and fake games ([`Writer`]).
//!
//! Numbers are little-endian. Floats that are not finite read as `None`.

use std::collections::HashMap;
use std::fmt;

use serde_json::{Value, json};

use crate::Channel;

/// The type of one field (or of each element of an array field).
#[derive(Clone, Copy)]
pub enum Ty {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    F32,
    F64,
    /// One byte, 0 or 1.
    Bool,
    /// 8-bit text of this many bytes, NUL-terminated if shorter. Read as
    /// UTF-8, falling back to Latin-1 byte by byte.
    Str(usize),
    /// UTF-16 text of this many code units, NUL-terminated if shorter.
    Wide(usize),
    /// A nested struct.
    Struct(&'static Layout),
}

impl fmt::Debug for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::U8 => f.write_str("U8"),
            Self::I8 => f.write_str("I8"),
            Self::U16 => f.write_str("U16"),
            Self::I16 => f.write_str("I16"),
            Self::U32 => f.write_str("U32"),
            Self::I32 => f.write_str("I32"),
            Self::U64 => f.write_str("U64"),
            Self::I64 => f.write_str("I64"),
            Self::F32 => f.write_str("F32"),
            Self::F64 => f.write_str("F64"),
            Self::Bool => f.write_str("Bool"),
            Self::Str(n) => write!(f, "Str({n})"),
            Self::Wide(n) => write!(f, "Wide({n})"),
            Self::Struct(l) => write!(f, "Struct({})", l.name),
        }
    }
}

impl Ty {
    pub fn size(self) -> usize {
        match self {
            Self::U8 | Self::I8 | Self::Bool => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::U64 | Self::I64 | Self::F64 => 8,
            Self::Str(n) => n,
            Self::Wide(n) => 2 * n,
            Self::Struct(l) => l.size,
        }
    }

    /// The natural alignment, before `#pragma pack` lowers it.
    fn align(self) -> usize {
        match self {
            Self::Str(_) => 1,
            Self::Wide(_) => 2,
            Self::Struct(l) => l.align,
            t => t.size(),
        }
    }

    fn is_text(self) -> bool {
        matches!(self, Self::Str(_) | Self::Wide(_))
    }
}

/// One declared field, in struct order.
#[derive(Debug, Clone, Copy)]
pub struct Def {
    pub name: &'static str,
    pub ty: Ty,
    /// Array length; 1 for a single value.
    pub count: usize,
    pub unit: &'static str,
    pub desc: &'static str,
    /// The first version of the struct that has it (0: always).
    pub since: u32,
    /// Padding, reserved bytes, kept only for the offsets: never passed on.
    pub hidden: bool,
}

impl Def {
    pub const fn new(name: &'static str, ty: Ty) -> Self {
        Self {
            name,
            ty,
            count: 1,
            unit: "",
            desc: "",
            since: 0,
            hidden: false,
        }
    }

    /// An array of `count`.
    pub const fn n(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    pub const fn unit(mut self, unit: &'static str) -> Self {
        self.unit = unit;
        self
    }

    pub const fn desc(mut self, desc: &'static str) -> Self {
        self.desc = desc;
        self
    }

    pub const fn since(mut self, version: u32) -> Self {
        self.since = version;
        self
    }

    pub const fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
}

/// Shorthand for [`Def::new`].
pub const fn def(name: &'static str, ty: Ty) -> Def {
    Def::new(name, ty)
}

/// Reserved bytes: `n` bytes kept for the offsets only.
pub const fn pad(name: &'static str, n: usize) -> Def {
    Def::new(name, Ty::U8).n(n).hidden()
}

/// A placed field.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub name: &'static str,
    pub ty: Ty,
    pub count: usize,
    /// From the start of the struct.
    pub offset: usize,
    pub unit: &'static str,
    pub desc: &'static str,
    pub since: u32,
    pub hidden: bool,
}

impl Field {
    /// Bytes of the whole field, every element.
    pub fn size(&self) -> usize {
        self.ty.size() * self.count
    }

    fn elem(&self, i: usize) -> Option<usize> {
        (i < self.count).then(|| self.offset + i * self.ty.size())
    }
}

/// A struct: its fields at their offsets.
#[derive(Debug)]
pub struct Layout {
    pub name: &'static str,
    pub fields: Vec<Field>,
    /// Of the whole struct, padded to its alignment.
    pub size: usize,
    pub align: usize,
    index: HashMap<&'static str, usize>,
}

fn round_up(n: usize, to: usize) -> usize {
    n.div_ceil(to) * to
}

impl Layout {
    /// Places `defs` by the C rules under `#pragma pack(pack)`: each field on
    /// the smaller of its own alignment and `pack`, the struct padded to the
    /// largest of those.
    ///
    /// # Panics
    ///
    /// On a name declared twice or a `pack` that is not a power of two: both
    /// are mistakes in the table.
    pub fn new(name: &'static str, pack: usize, defs: &[Def]) -> Self {
        assert!(pack.is_power_of_two(), "{name}: pack {pack}");
        let mut fields = Vec::with_capacity(defs.len());
        let mut index = HashMap::with_capacity(defs.len());
        let mut at = 0;
        let mut align = 1;
        for d in defs {
            let a = d.ty.align().min(pack).max(1);
            align = align.max(a);
            at = round_up(at, a);
            assert!(
                index.insert(d.name, fields.len()).is_none(),
                "{name}: {} declared twice",
                d.name
            );
            fields.push(Field {
                name: d.name,
                ty: d.ty,
                count: d.count,
                offset: at,
                unit: d.unit,
                desc: d.desc,
                since: d.since,
                hidden: d.hidden,
            });
            at += d.ty.size() * d.count;
        }
        Self {
            name,
            fields,
            size: round_up(at, align),
            align,
            index,
        }
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.index.get(name).map(|i| &self.fields[*i])
    }

    /// Where a path (`a.b[2].c`, `a[1]`) lies: the last field and the offset
    /// of its element (the first when the last part has no index).
    pub fn locate(&self, path: &str, version: u32) -> Option<(&Field, usize)> {
        let mut layout = self;
        let mut base = 0;
        let mut parts = path.split('.').peekable();
        while let Some(part) = parts.next() {
            let (name, i) = split_index(part)?;
            let f = layout.field(name).filter(|f| f.since <= version)?;
            let at = base + f.elem(i)?;
            if parts.peek().is_none() {
                return Some((f, at));
            }
            let Ty::Struct(inner) = f.ty else {
                return None;
            };
            layout = inner;
            base = at;
        }
        None
    }
}

/// `name[3]` → (`name`, 3); `name` → (`name`, 0).
fn split_index(part: &str) -> Option<(&str, usize)> {
    match part.split_once('[') {
        None => Some((part, 0)),
        Some((name, rest)) => Some((name, rest.strip_suffix(']')?.trim().parse().ok()?)),
    }
}

/// One struct's bytes read through its layout. Fields beyond the bytes (an
/// older game version, a short page) read as missing.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub layout: &'a Layout,
    pub bytes: &'a [u8],
    /// Fields declared `since` a later version read as missing.
    pub version: u32,
}

impl fmt::Debug for View<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("layout", &self.layout.name)
            .field("len", &self.bytes.len())
            .field("version", &self.version)
            .finish()
    }
}

/// A number read from bytes of type `ty`.
fn number(ty: Ty, b: &[u8]) -> Option<Num> {
    Some(match ty {
        Ty::U8 | Ty::Bool => Num::Int(i64::from(*b.first()?)),
        Ty::I8 => Num::Int(i64::from(*b.first()? as i8)),
        Ty::U16 => Num::Int(i64::from(u16::from_le_bytes(b.try_into().ok()?))),
        Ty::I16 => Num::Int(i64::from(i16::from_le_bytes(b.try_into().ok()?))),
        Ty::U32 => Num::Int(i64::from(u32::from_le_bytes(b.try_into().ok()?))),
        Ty::I32 => Num::Int(i64::from(i32::from_le_bytes(b.try_into().ok()?))),
        Ty::U64 => Num::Uint(u64::from_le_bytes(b.try_into().ok()?)),
        Ty::I64 => Num::Int(i64::from_le_bytes(b.try_into().ok()?)),
        Ty::F32 => Num::F32(f32::from_le_bytes(b.try_into().ok()?)),
        Ty::F64 => Num::F64(f64::from_le_bytes(b.try_into().ok()?)),
        Ty::Str(_) | Ty::Wide(_) | Ty::Struct(_) => return None,
    })
}

#[derive(Debug, Clone, Copy)]
enum Num {
    Int(i64),
    Uint(u64),
    F32(f32),
    F64(f64),
}

impl Num {
    fn f64(self) -> Option<f64> {
        let v = match self {
            Self::Int(i) => i as f64,
            Self::Uint(u) => u as f64,
            Self::F32(x) => f64::from(x),
            Self::F64(x) => x,
        };
        v.is_finite().then_some(v)
    }

    fn i64(self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(i),
            Self::Uint(u) => i64::try_from(u).ok(),
            // Only whole numbers stored as floats.
            Self::F32(_) | Self::F64(_) => {
                self.f64().filter(|v| v.fract() == 0.0).map(|v| v as i64)
            }
        }
    }

    fn json(self) -> Value {
        match self {
            Self::Int(i) => json!(i),
            Self::Uint(u) => json!(u),
            // `0.1f32` as `0.1`, not `0.10000000149011612`. Not finite: null.
            Self::F32(x) => x
                .to_string()
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map_or(Value::Null, Value::Number),
            Self::F64(x) => json!(x),
        }
    }
}

/// Text without the NUL padding and surrounding spaces.
fn text(ty: Ty, b: &[u8]) -> Option<String> {
    let s = match ty {
        Ty::Str(_) => {
            let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
            let b = &b[..end];
            match std::str::from_utf8(b) {
                Ok(s) => s.to_string(),
                // Windows-1252 games: Latin-1 is right for the letters
                // drivers' names use.
                Err(_) => b.iter().map(|c| char::from(*c)).collect(),
            }
        }
        Ty::Wide(_) => {
            let units: Vec<u16> = b
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|u| *u != 0)
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => return None,
    };
    Some(s.trim().to_string())
}

impl<'a> View<'a> {
    pub fn new(layout: &'a Layout, bytes: &'a [u8]) -> Self {
        Self {
            layout,
            bytes,
            version: u32::MAX,
        }
    }

    /// Reads as version `version` of the struct.
    pub fn with_version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    fn raw(&self, path: &str) -> Option<(&'a Field, &'a [u8])> {
        let (f, at) = self.layout.locate(path, self.version)?;
        Some((f, self.bytes.get(at..at.checked_add(f.ty.size())?)?))
    }

    /// The nested struct at `path` (`mVehicles[3]`).
    pub fn sub(&self, path: &str) -> Option<View<'a>> {
        let (f, at) = self.layout.locate(path, self.version)?;
        let Ty::Struct(inner) = f.ty else {
            return None;
        };
        Some(View {
            layout: inner,
            bytes: self.bytes.get(at..at.checked_add(inner.size)?)?,
            version: self.version,
        })
    }

    /// Whether the bytes reach the field.
    pub fn has(&self, path: &str) -> bool {
        self.raw(path).is_some()
    }

    pub fn f64(&self, path: &str) -> Option<f64> {
        let (f, b) = self.raw(path)?;
        number(f.ty, b)?.f64()
    }

    pub fn i64(&self, path: &str) -> Option<i64> {
        let (f, b) = self.raw(path)?;
        number(f.ty, b)?.i64()
    }

    pub fn i32(&self, path: &str) -> Option<i32> {
        self.i64(path).and_then(|v| i32::try_from(v).ok())
    }

    pub fn u32(&self, path: &str) -> Option<u32> {
        self.i64(path).and_then(|v| u32::try_from(v).ok())
    }

    pub fn bool(&self, path: &str) -> Option<bool> {
        self.i64(path).map(|v| v != 0)
    }

    /// Text; `None` when empty.
    pub fn text(&self, path: &str) -> Option<String> {
        let (f, b) = self.raw(path)?;
        text(f.ty, b).filter(|s| !s.is_empty())
    }

    /// The first `N` elements of a number array, e.g. four wheels.
    pub fn arr<const N: usize>(&self, path: &str) -> [Option<f64>; N] {
        let Some((f, at)) = self.layout.locate(path, self.version) else {
            return [None; N];
        };
        // `a[2]` starts at the third element: only the rest of `a` is read.
        let first = path
            .rsplit('.')
            .next()
            .and_then(split_index)
            .map_or(0, |(_, i)| i);
        let left = f.count.saturating_sub(first);
        std::array::from_fn(|i| {
            let start = at + i * f.ty.size();
            (i < left)
                .then(|| self.bytes.get(start..start + f.ty.size()))
                .flatten()
                .and_then(|b| number(f.ty, b)?.f64())
        })
    }

    /// One element of a field as JSON: a number, a text, or an object for a
    /// nested struct.
    fn elem_json(&self, f: &Field, i: usize) -> Option<Value> {
        let at = f.elem(i)?;
        let b = self.bytes.get(at..at.checked_add(f.ty.size())?)?;
        match f.ty {
            Ty::Struct(inner) => Some(Value::Object(
                View {
                    layout: inner,
                    bytes: b,
                    version: self.version,
                }
                .object(),
            )),
            t if t.is_text() => text(t, b).map(Value::from),
            t => number(t, b).map(Num::json),
        }
    }

    /// One field as JSON: an array for arrays (but text, which is one value).
    pub fn value(&self, f: &Field) -> Option<Value> {
        if f.count == 1 {
            return self.elem_json(f, 0);
        }
        let v: Option<Vec<Value>> = (0..f.count).map(|i| self.elem_json(f, i)).collect();
        v.map(Value::Array)
    }

    fn visible(&self) -> impl Iterator<Item = &'a Field> + use<'a> {
        let version = self.version;
        self.layout
            .fields
            .iter()
            .filter(move |f| !f.hidden && f.since <= version)
    }

    /// Every visible field as one JSON object, nested structs as objects.
    pub fn object(&self) -> serde_json::Map<String, Value> {
        self.visible()
            .filter_map(|f| Some((f.name.to_string(), self.value(f)?)))
            .collect()
    }

    /// Every visible field under `prefix.` and its own name. Nested structs
    /// are opened (`prefix.mWheels[2].mPressure`); arrays of numbers stay
    /// one channel.
    pub fn channels(&self, prefix: &str) -> Vec<Channel> {
        let mut out = Vec::new();
        self.push_channels(prefix, &mut out);
        out
    }

    fn push_channels(&self, prefix: &str, out: &mut Vec<Channel>) {
        for f in self.visible() {
            let name = if prefix.is_empty() {
                f.name.to_string()
            } else {
                format!("{prefix}.{}", f.name)
            };
            if let Ty::Struct(inner) = f.ty {
                for i in 0..f.count {
                    let Some(at) = f.elem(i) else { continue };
                    let Some(b) = self.bytes.get(at..at + inner.size) else {
                        continue;
                    };
                    let sub = View {
                        layout: inner,
                        bytes: b,
                        version: self.version,
                    };
                    let name = if f.count == 1 {
                        name.clone()
                    } else {
                        format!("{name}[{i}]")
                    };
                    sub.push_channels(&name, out);
                }
            } else if let Some(value) = self.value(f) {
                out.push(Channel {
                    name,
                    unit: f.unit.to_string(),
                    description: f.desc.to_string(),
                    value,
                });
            }
        }
    }
}

/// Writes values into a struct's bytes: for tests and for faking a game.
///
/// # Panics
///
/// On a path the layout does not have or a value of the wrong kind: both are
/// mistakes in the test.
pub struct Writer<'a> {
    pub layout: &'a Layout,
    pub bytes: Vec<u8>,
}

impl<'a> Writer<'a> {
    pub fn new(layout: &'a Layout) -> Self {
        Self {
            layout,
            bytes: vec![0; layout.size],
        }
    }

    fn slot(&mut self, path: &str) -> (Ty, &mut [u8]) {
        let (f, at) = self
            .layout
            .locate(path, u32::MAX)
            .unwrap_or_else(|| panic!("{}: no field {path}", self.layout.name));
        let ty = f.ty;
        (ty, &mut self.bytes[at..at + ty.size()])
    }

    /// A number, converted to the field's type (whole numbers rounded).
    pub fn set(&mut self, path: &str, v: f64) -> &mut Self {
        let (ty, b) = self.slot(path);
        let int = v.round();
        match ty {
            Ty::U8 | Ty::Bool => b[0] = int as u8,
            Ty::I8 => b[0] = (int as i8) as u8,
            Ty::U16 => b.copy_from_slice(&(int as u16).to_le_bytes()),
            Ty::I16 => b.copy_from_slice(&(int as i16).to_le_bytes()),
            Ty::U32 => b.copy_from_slice(&(int as u32).to_le_bytes()),
            Ty::I32 => b.copy_from_slice(&(int as i32).to_le_bytes()),
            Ty::U64 => b.copy_from_slice(&(int as u64).to_le_bytes()),
            Ty::I64 => b.copy_from_slice(&(int as i64).to_le_bytes()),
            Ty::F32 => b.copy_from_slice(&(v as f32).to_le_bytes()),
            Ty::F64 => b.copy_from_slice(&v.to_le_bytes()),
            t => panic!("{path} is {t:?}, not a number"),
        }
        self
    }

    /// The elements of an array from the first, e.g. four wheels.
    pub fn set_all(&mut self, path: &str, vs: &[f64]) -> &mut Self {
        // `a.b` or `a.b[2]`: from that element on.
        let (base, from) = match path.strip_suffix(']').and_then(|p| p.rsplit_once('[')) {
            Some((b, i)) => (b, i.trim().parse().unwrap_or(0)),
            None => (path, 0),
        };
        for (i, v) in vs.iter().enumerate() {
            self.set(&format!("{base}[{}]", from + i), *v);
        }
        self
    }

    pub fn text(&mut self, path: &str, s: &str) -> &mut Self {
        let (ty, b) = self.slot(path);
        b.fill(0);
        match ty {
            Ty::Str(n) => {
                let s = s.as_bytes();
                let len = s.len().min(n.saturating_sub(1));
                b[..len].copy_from_slice(&s[..len]);
            }
            Ty::Wide(n) => {
                for (i, u) in s.encode_utf16().take(n.saturating_sub(1)).enumerate() {
                    b[2 * i..2 * i + 2].copy_from_slice(&u.to_le_bytes());
                }
            }
            t => panic!("{path} is {t:?}, not text"),
        }
        self
    }

    /// Raw bytes of a nested struct, e.g. one written by its own [`Writer`].
    pub fn bytes(&mut self, path: &str, bytes: &[u8]) -> &mut Self {
        let (_, b) = self.slot(path);
        let n = b.len().min(bytes.len());
        b[..n].copy_from_slice(&bytes[..n]);
        self
    }

    pub fn view(&self) -> View<'_> {
        View::new(self.layout, &self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;

    static WHEEL: LazyLock<Layout> = LazyLock::new(|| {
        Layout::new(
            "Wheel",
            4,
            &[
                def("temp", Ty::F64).n(3).unit("K"),
                def("flat", Ty::Bool),
                def("pressure", Ty::F32).unit("kPa"),
            ],
        )
    });

    static CAR: LazyLock<Layout> = LazyLock::new(|| {
        Layout::new(
            "Car",
            8,
            &[
                def("id", Ty::I32),
                def("time", Ty::F64).unit("s"),
                def("gear", Ty::I8),
                def("name", Ty::Str(8)),
                def("wheels", Ty::Struct(&WHEEL)).n(4),
                def("wide", Ty::Wide(4)),
                def("big", Ty::U64),
                pad("_spare", 3),
                def("late", Ty::U16).since(2),
            ],
        )
    });

    #[test]
    fn fields_sit_where_c_puts_them() {
        // pack(4): the doubles sit on 4, the struct on 4.
        assert_eq!(WHEEL.field("temp").unwrap().offset, 0);
        assert_eq!(WHEEL.field("flat").unwrap().offset, 24);
        assert_eq!(WHEEL.field("pressure").unwrap().offset, 28);
        assert_eq!((WHEEL.size, WHEEL.align), (32, 4));
        // pack(8): the double after an int moves to 8.
        let at = |n: &str| CAR.field(n).unwrap().offset;
        assert_eq!(at("id"), 0);
        assert_eq!(at("time"), 8);
        assert_eq!(at("gear"), 16);
        assert_eq!(at("name"), 17);
        // The 4-aligned struct after 25 bytes.
        assert_eq!(at("wheels"), 28);
        assert_eq!(at("wide"), 28 + 4 * 32);
        // The u64 after 164 bytes moves to 168.
        assert_eq!(at("big"), 168);
        assert_eq!(at("_spare"), 176);
        assert_eq!(at("late"), 180);
        assert_eq!((CAR.size, CAR.align), (184, 8));
        // Sizes of whole fields and of elements.
        assert_eq!(CAR.field("wheels").unwrap().size(), 4 * 32);
        assert_eq!(WHEEL.field("temp").unwrap().size(), 24);
        assert_eq!(CAR.field("wide").unwrap().size(), 8);
        assert_eq!(Ty::Wide(4).size(), 8);
        assert_eq!(Ty::Str(5).size(), 5);
    }

    #[test]
    fn packing_of_one_leaves_no_gaps() {
        let l = Layout::new(
            "Packet",
            1,
            &[def("a", Ty::U8), def("b", Ty::F64), def("c", Ty::U16)],
        );
        assert_eq!(l.field("b").unwrap().offset, 1);
        assert_eq!(l.field("c").unwrap().offset, 9);
        assert_eq!(l.size, 11);
    }

    #[test]
    #[should_panic(expected = "declared twice")]
    fn a_name_twice_is_a_mistake() {
        Layout::new("X", 4, &[def("a", Ty::U8), def("a", Ty::U8)]);
    }

    fn car() -> Writer<'static> {
        let mut w = Writer::new(&CAR);
        w.set("id", -7.0)
            .set("time", 83.125)
            .set("gear", -1.0)
            .text("name", "Max")
            .set("wheels[2].pressure", 180.5)
            .set_all("wheels[1].temp", &[350.0, 351.0, 352.0])
            .set("wheels[3].flat", 1.0)
            .text("wide", "日本")
            .set("big", 5e12)
            .set("late", 9.0);
        w
    }

    #[test]
    fn values_read_by_path() {
        let w = car();
        let v = w.view();
        assert_eq!(v.i32("id"), Some(-7));
        assert_eq!(v.f64("time"), Some(83.125));
        assert_eq!(v.i64("gear"), Some(-1));
        assert_eq!(v.text("name").as_deref(), Some("Max"));
        assert_eq!(v.text("wide").as_deref(), Some("日本"));
        assert_eq!(v.f64("wheels[2].pressure"), Some(180.5));
        assert_eq!(v.f64("wheels[1].temp[2]"), Some(352.0));
        assert_eq!(
            v.arr::<3>("wheels[1].temp"),
            [Some(350.0), Some(351.0), Some(352.0)]
        );
        assert_eq!(v.bool("wheels[3].flat"), Some(true));
        assert_eq!(v.bool("wheels[0].flat"), Some(false));
        assert_eq!(v.i64("big"), Some(5_000_000_000_000));
        assert_eq!(v.sub("wheels[2]").unwrap().f64("pressure"), Some(180.5));
        // Out of range, a missing name, a struct read as a number.
        assert_eq!(v.f64("wheels[4].pressure"), None);
        // One past the end, though the bytes are there (the flag after it).
        assert_eq!(v.f64("wheels[1].temp[3]"), None);
        assert_eq!(v.u32("late"), Some(9));
        assert_eq!(v.u32("id"), None, "negative");
        assert_eq!(v.f64("nope"), None);
        assert_eq!(v.f64("wheels"), None);
        assert!(v.sub("time").is_none());
        assert_eq!(v.f64("time.x"), None);
        assert_eq!(v.f64("wheels[x].pressure"), None);
        assert_eq!(v.arr::<2>("nope"), [None, None]);
        // An array shorter than asked.
        assert_eq!(v.arr::<4>("wheels[1].temp")[3], None);
        // Starting inside an array reads only the rest of it, not the
        // field after it.
        assert_eq!(v.arr::<2>("wheels[1].temp[2]"), [Some(352.0), None]);
        assert_eq!(v.arr::<2>("wheels[1].temp[1]"), [Some(351.0), Some(352.0)]);
    }

    #[test]
    fn short_bytes_and_older_versions_read_as_missing() {
        let w = car();
        let short = View::new(&CAR, &w.bytes[..100]);
        assert_eq!(short.f64("time"), Some(83.125));
        assert_eq!(short.f64("wheels[3].pressure"), None);
        assert!(!short.has("big"));
        assert!(short.has("time"));
        let v1 = View::new(&CAR, &w.bytes).with_version(1);
        assert_eq!(v1.i64("late"), None);
        assert_eq!(v1.with_version(2).i64("late"), Some(9));
        assert!(!v1.object().contains_key("late"));
    }

    #[test]
    fn floats_that_are_not_numbers_are_missing() {
        let mut w = Writer::new(&CAR);
        w.set("time", f64::NAN)
            .set("wheels[0].pressure", f64::INFINITY);
        let v = w.view();
        assert_eq!(v.f64("time"), None);
        assert_eq!(v.f64("wheels[0].pressure"), None);
        assert_eq!(v.object()["time"], Value::Null);
        // Fractions are not whole numbers.
        w.set("time", 1.5);
        assert_eq!(w.view().i64("time"), None);
        w.set("time", 3.0);
        assert_eq!(w.view().i64("time"), Some(3));
    }

    #[test]
    fn text_falls_back_to_latin1() {
        let mut w = Writer::new(&CAR);
        w.bytes[17..21].copy_from_slice(&[b'J', 0xF6, b'r', 0]);
        assert_eq!(w.view().text("name").as_deref(), Some("Jör"));
        w.text("name", "  ");
        assert_eq!(w.view().text("name"), None);
        // Longer than the field: cut, keeping the NUL.
        w.text("name", "abcdefghij");
        assert_eq!(w.view().text("name").as_deref(), Some("abcdefg"));
    }

    #[test]
    fn channels_open_structs_and_skip_padding() {
        let w = car();
        let ch = w.view().channels("car");
        let get = |n: &str| ch.iter().find(|c| c.name == n);
        assert_eq!(get("car.id").unwrap().value, json!(-7));
        assert_eq!(get("car.time").unwrap().unit, "s");
        assert_eq!(get("car.wheels[2].pressure").unwrap().value, json!(180.5));
        assert_eq!(get("car.wheels[2].pressure").unwrap().unit, "kPa");
        assert_eq!(
            get("car.wheels[1].temp").unwrap().value,
            json!([350.0, 351.0, 352.0])
        );
        assert_eq!(get("car.name").unwrap().value, json!("Max"));
        assert!(get("car._spare").is_none());
        // Seven top-level values (id, time, gear, name, wide, big, late) and
        // three per wheel.
        assert_eq!(ch.len(), 7 + 4 * 3);
        let unprefixed = w.view().channels("");
        assert!(unprefixed.iter().any(|c| c.name == "wheels[0].flat"));
    }

    #[test]
    fn objects_nest_and_f32_stays_short() {
        let mut w = car();
        w.set("wheels[0].pressure", 0.1);
        let o = w.view().object();
        assert_eq!(o["wheels"][0]["pressure"], json!(0.1));
        assert_eq!(o["wheels"][2]["pressure"], json!(180.5));
        assert_eq!(o["name"], json!("Max"));
        assert_eq!(o["big"], json!(5_000_000_000_000u64));
        assert!(!o.contains_key("_spare"));
    }

    #[test]
    fn every_integer_width_round_trips() {
        let l = Layout::new(
            "Ints",
            8,
            &[
                def("u8", Ty::U8),
                def("i8", Ty::I8),
                def("u16", Ty::U16),
                def("i16", Ty::I16),
                def("u32", Ty::U32),
                def("i32", Ty::I32),
                def("u64", Ty::U64),
                def("i64", Ty::I64),
                def("f32", Ty::F32),
            ],
        );
        let mut w = Writer::new(&l);
        for (n, v) in [
            ("u8", 250.0),
            ("i8", -100.0),
            ("u16", 60000.0),
            ("i16", -30000.0),
            ("u32", 4e9),
            ("i32", -2e9),
            ("u64", 1e15),
            ("i64", -1e15),
            ("f32", 2.5),
        ] {
            w.set(n, v);
            assert_eq!(w.view().f64(n), Some(v), "{n}");
        }
        assert_eq!(w.view().i32("u32"), None, "too big for i32");
        assert_eq!(w.view().u32("i32"), None, "negative");
        let mut big = Writer::new(&l);
        big.set("u64", 1.8e19);
        assert_eq!(big.view().i64("u64"), None, "too big for i64");
        assert_eq!(
            big.view().object()["u64"],
            json!(18_000_000_000_000_000_000u64)
        );
        assert_eq!(format!("{:?}", Ty::Struct(&WHEEL)), "Struct(Wheel)");
        assert!(format!("{:?}", w.view()).contains("Ints"));
    }

    #[test]
    #[should_panic(expected = "no field")]
    fn writing_a_missing_field_is_a_mistake() {
        Writer::new(&CAR).set("nope", 1.0);
    }

    #[test]
    #[should_panic(expected = "not a number")]
    fn writing_text_as_a_number_is_a_mistake() {
        Writer::new(&CAR).set("name", 1.0);
    }

    #[test]
    fn nested_bytes_are_copied_in() {
        let mut wheel = Writer::new(&WHEEL);
        wheel.set("pressure", 200.0);
        let mut w = Writer::new(&CAR);
        w.bytes("wheels[1]", &wheel.bytes);
        assert_eq!(w.view().f64("wheels[1].pressure"), Some(200.0));
    }
}
