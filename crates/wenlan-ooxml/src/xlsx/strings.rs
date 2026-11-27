//! The SST is addressed by an ordinal, not by cell order. Spill both the values
//! and their offset index to local temporary files once the small-table budget
//! is exhausted. Thus even unused strings do not cause an unbounded RAM index.
use super::*;
use std::fs::File;
use std::io::SeekFrom;
const HEAP_BUDGET: usize = 1024 * 1024;
pub(super) enum Strings {
    Memory {
        heap: usize,
        items: Vec<String>,
    },
    Spool {
        count: u64,
        offset: u64,
        values: File,
        index: File,
    },
}
impl Default for Strings {
    fn default() -> Self {
        Self::Memory {
            heap: 0,
            items: Vec::new(),
        }
    }
}
impl Strings {
    pub(super) fn push(&mut self, value: String) -> io::Result<()> {
        if let Self::Memory { heap, items } = self {
            let used = value.len() + std::mem::size_of::<String>();
            if used <= HEAP_BUDGET.saturating_sub(*heap) {
                *heap += used;
                items.push(value);
                return Ok(());
            }
            let old = std::mem::take(items);
            *self = Self::Spool {
                count: 0,
                offset: 0,
                values: tempfile::tempfile()?,
                index: tempfile::tempfile()?,
            };
            for item in old {
                self.push(item)?
            }
        }
        if let Self::Spool {
            count,
            offset,
            values,
            index,
        } = self
        {
            let len = value.len() as u64;
            index.write_all(&offset.to_le_bytes())?;
            index.write_all(&len.to_le_bytes())?;
            values.write_all(value.as_bytes())?;
            *offset += len;
            *count += 1;
        }
        Ok(())
    }
    pub(super) fn get(&mut self, i: usize) -> io::Result<String> {
        match self {
            Self::Memory { items, .. } => items
                .get(i)
                .cloned()
                .ok_or_else(|| bad("SST index out of bounds")),
            Self::Spool {
                count,
                values,
                index,
                ..
            } => {
                if i as u64 >= *count {
                    return Err(bad("SST index out of bounds"));
                }
                index.seek(SeekFrom::Start(i as u64 * 16))?;
                let mut record = [0; 16];
                index.read_exact(&mut record)?;
                let at = u64::from_le_bytes(record[..8].try_into().expect("index record"));
                let len = u64::from_le_bytes(record[8..].try_into().expect("index record"));
                values.seek(SeekFrom::Start(at))?;
                let mut bytes = vec![0; usize::try_from(len).map_err(bad)?];
                values.read_exact(&mut bytes)?;
                String::from_utf8(bytes).map_err(bad)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn large_shared_string_table_spills_values_and_index_with_random_access() {
        let mut table = Strings::default();
        for i in 0..1600 {
            table.push(format!("{}-{i}", "汉".repeat(250))).unwrap()
        }
        assert!(matches!(table, Strings::Spool { .. }));
        for i in [1599, 0, 1450, 21] {
            assert_eq!(table.get(i).unwrap(), format!("{}-{i}", "汉".repeat(250)))
        }
        assert!(table.get(1600).is_err())
    }
}
