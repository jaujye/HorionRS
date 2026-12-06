//! A small NBT reader for schematic files.
//!
//! Bedrock files (`.mcstructure`) are little-endian; Java files (`.litematic`, after gzip)
//! are big-endian, so the byte order is a parameter. Large integer lists and arrays are
//! not copied: they stay as byte ranges of the source, so a schematic's block indices
//! can be decoded a few thousand at a time within a frame's fuel budget.

/// Byte order of every multi-byte number and length in the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    Little,
    Big,
}

/// Lists of this many integers or more stay as a byte range instead of a `Vec`.
const LAZY_INTS: usize = 64;
/// Deeper nesting than this is refused, so a hostile file cannot overflow the stack.
const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    List(Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    /// `count` 32-bit integers starting at byte `offset` of the source (list or int array).
    Ints { offset: usize, count: usize },
    /// `count` 64-bit integers starting at byte `offset` (long array or list of longs).
    Longs { offset: usize, count: usize },
    /// `count` bytes starting at byte `offset`.
    Bytes { offset: usize, count: usize },
}

impl Tag {
    /// The named child of a compound.
    pub fn get(&self, name: &str) -> Option<&Tag> {
        match self {
            Self::Compound(entries) => entries.iter().find(|(key, _)| key == name).map(|(_, v)| v),
            _ => None,
        }
    }

    /// An integer of any width, widened.
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Byte(v) => Some(v.into()),
            Self::Short(v) => Some(v.into()),
            Self::Int(v) => Some(v.into()),
            Self::Long(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Tag]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }
}

/// Reads integers out of the source bytes a lazy [`Tag`] points into.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub bytes: &'a [u8],
    pub order: Order,
}

impl Source<'_> {
    /// Integer `index` of a lazy list: `Ints` entries, or short lists parsed eagerly.
    pub fn int(&self, tag: &Tag, index: usize) -> Option<i32> {
        match tag {
            Tag::Ints { offset, count } if index < *count => {
                let at = offset + index * 4;
                let raw: [u8; 4] = self.bytes.get(at..at + 4)?.try_into().ok()?;
                Some(match self.order {
                    Order::Little => i32::from_le_bytes(raw),
                    Order::Big => i32::from_be_bytes(raw),
                })
            }
            Tag::List(items) => items.get(index)?.as_i64().map(|v| v as i32),
            _ => None,
        }
    }

    /// Long `index` of a lazy long array; `.litematic` block states are packed in these.
    #[allow(dead_code)]
    pub fn long(&self, tag: &Tag, index: usize) -> Option<i64> {
        match tag {
            Tag::Longs { offset, count } if index < *count => {
                let at = offset + index * 8;
                let raw: [u8; 8] = self.bytes.get(at..at + 8)?.try_into().ok()?;
                Some(match self.order {
                    Order::Little => i64::from_le_bytes(raw),
                    Order::Big => i64::from_be_bytes(raw),
                })
            }
            Tag::List(items) => items.get(index)?.as_i64(),
            _ => None,
        }
    }
}

/// Number of entries of a list or lazy list.
pub fn len(tag: &Tag) -> usize {
    match tag {
        Tag::List(items) => items.len(),
        Tag::Ints { count, .. } | Tag::Longs { count, .. } | Tag::Bytes { count, .. } => *count,
        _ => 0,
    }
}

/// Parses the root tag, which must be a named compound; the root name is dropped.
pub fn parse(bytes: &[u8], order: Order) -> Result<Tag, String> {
    let mut reader = Reader {
        bytes,
        at: 0,
        order,
    };
    if reader.u8()? != 10 {
        return Err("根標籤不是 compound".into());
    }
    reader.string()?;
    reader.payload(10, 0)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    order: Order,
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(count).filter(|end| *end <= self.bytes.len());
        let end = end.ok_or("檔案提早結束")?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut raw: [u8; N] = self.take(N)?.try_into().map_err(|_| "長度錯誤")?;
        if self.order == Order::Big {
            raw.reverse();
        }
        Ok(raw)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    fn count(&mut self) -> Result<usize, String> {
        usize::try_from(self.i32()?).map_err(|_| "負的長度".into())
    }

    fn string(&mut self) -> Result<String, String> {
        let length = u16::from_le_bytes(self.array()?) as usize;
        let raw = self.take(length)?;
        // Java writes modified UTF-8; names and block states are ASCII in practice.
        Ok(String::from_utf8_lossy(raw).into_owned())
    }

    /// Skips `count` fixed-size elements and returns where they start.
    fn span(&mut self, count: usize, width: usize) -> Result<usize, String> {
        let start = self.at;
        self.take(count.checked_mul(width).ok_or("長度溢位")?)?;
        Ok(start)
    }

    fn payload(&mut self, kind: u8, depth: usize) -> Result<Tag, String> {
        if depth > MAX_DEPTH {
            return Err("巢狀太深".into());
        }
        Ok(match kind {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(f32::from_le_bytes(self.array()?)),
            6 => Tag::Double(f64::from_le_bytes(self.array()?)),
            7 => {
                let count = self.count()?;
                Tag::Bytes {
                    offset: self.span(count, 1)?,
                    count,
                }
            }
            8 => Tag::String(self.string()?),
            9 => {
                let element = self.u8()?;
                let count = self.count()?;
                match element {
                    3 if count >= LAZY_INTS => Tag::Ints {
                        offset: self.span(count, 4)?,
                        count,
                    },
                    4 if count >= LAZY_INTS => Tag::Longs {
                        offset: self.span(count, 8)?,
                        count,
                    },
                    _ => {
                        // Every element takes at least one byte; this bounds the allocation.
                        if count > self.bytes.len() - self.at && element != 0 {
                            return Err("列表長度超過檔案".into());
                        }
                        let mut items = Vec::with_capacity(count.min(4096));
                        for _ in 0..count {
                            items.push(self.payload(element, depth + 1)?);
                        }
                        Tag::List(items)
                    }
                }
            }
            10 => {
                let mut entries = Vec::new();
                loop {
                    let child = self.u8()?;
                    if child == 0 {
                        break;
                    }
                    let name = self.string()?;
                    entries.push((name, self.payload(child, depth + 1)?));
                }
                Tag::Compound(entries)
            }
            11 => {
                let count = self.count()?;
                Tag::Ints {
                    offset: self.span(count, 4)?,
                    count,
                }
            }
            12 => {
                let count = self.count()?;
                Tag::Longs {
                    offset: self.span(count, 8)?,
                    count,
                }
            }
            other => return Err(format!("未知的 NBT 標籤 {other}")),
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A little-endian NBT writer for building test files.
    #[derive(Default)]
    pub struct Writer(pub Vec<u8>);

    impl Writer {
        pub fn name(&mut self, kind: u8, name: &str) {
            self.0.push(kind);
            self.str(name);
        }
        pub fn str(&mut self, text: &str) {
            self.0.extend((text.len() as u16).to_le_bytes());
            self.0.extend(text.as_bytes());
        }
        pub fn int(&mut self, value: i32) {
            self.0.extend(value.to_le_bytes());
        }
        pub fn end(&mut self) {
            self.0.push(0);
        }
        pub fn int_list(&mut self, name: &str, values: &[i32]) {
            self.name(9, name);
            self.0.push(3);
            self.int(values.len() as i32);
            for value in values {
                self.int(*value);
            }
        }
    }

    #[test]
    fn reads_compounds_and_lazy_lists() {
        let mut w = Writer::default();
        w.name(10, "");
        w.name(8, "name");
        w.str("minecraft:stone");
        w.name(1, "flag");
        w.0.push(1);
        let long: Vec<i32> = (0..100).collect();
        w.int_list("many", &long);
        w.int_list("few", &[7, 8, 9]);
        w.end();

        let root = parse(&w.0, Order::Little).unwrap();
        assert_eq!(root.get("name").unwrap().as_str(), Some("minecraft:stone"));
        assert_eq!(root.get("flag").unwrap().as_i64(), Some(1));
        let source = Source {
            bytes: &w.0,
            order: Order::Little,
        };
        let many = root.get("many").unwrap();
        assert!(matches!(many, Tag::Ints { count: 100, .. }));
        assert_eq!(source.int(many, 42), Some(42));
        assert_eq!(source.int(many, 100), None);
        assert_eq!(source.int(root.get("few").unwrap(), 2), Some(9));
    }

    #[test]
    fn truncated_and_hostile_input_fails_cleanly() {
        assert!(parse(&[], Order::Little).is_err());
        assert!(parse(&[10, 0, 0, 9, 1, 0, b'a', 3, 255, 255, 255, 127], Order::Little).is_err());
        assert!(parse(&[10, 0, 0, 99, 0, 0], Order::Little).is_err());
        let mut deep = vec![10, 0, 0];
        for _ in 0..200 {
            deep.extend([10, 1, 0, b'a']);
        }
        assert!(parse(&deep, Order::Little).is_err());
    }
}
