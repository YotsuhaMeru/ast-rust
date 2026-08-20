use anyhow::{Context, Result, bail};

pub const HEADER_SIZE: usize = 11;
pub const INDEX_DATA_START: usize = 7;
pub const ENTRIES_START: usize = 11;
pub const MAX_INDEX_SIZE: usize = 256 * 1024 * 1024;
pub const MAX_FILE_COUNT: usize = 4_000_000;
pub const MAX_NAME_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    Pf2,
    Pf6,
    Pf8,
}

impl Version {
    pub fn magic(self) -> [u8; 3] {
        match self {
            Self::Pf2 => *b"pf2",
            Self::Pf6 => *b"pf6",
            Self::Pf8 => *b"pf8",
        }
    }

    pub fn encrypted(self) -> bool {
        self == Self::Pf8
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RawEntry {
    pub name: String,
    pub offset: u32,
    pub size: u32,
}

#[derive(Debug)]
pub(crate) struct ParsedIndex {
    pub version: Version,
    pub entries: Vec<RawEntry>,
}

pub(crate) fn parse_header(header: &[u8], archive_size: u64) -> Result<(Version, u32, u32)> {
    anyhow::ensure!(header.len() >= HEADER_SIZE, "PFS header is truncated");
    let version = match &header[..3] {
        b"pf2" => Version::Pf2,
        b"pf6" => Version::Pf6,
        b"pf8" => Version::Pf8,
        magic => bail!("invalid PFS magic: {:02x?}", magic),
    };
    let index_size = read_u32(header, 3)?;
    let file_count = read_u32(header, 7)?;
    let index_size_usize = usize::try_from(index_size).context("PFS index size is unsupported")?;
    anyhow::ensure!(
        index_size_usize >= 4,
        "PFS index is smaller than the file-count field"
    );
    anyhow::ensure!(
        index_size_usize <= MAX_INDEX_SIZE,
        "PFS index is unreasonably large: {index_size} bytes"
    );
    anyhow::ensure!(
        usize::try_from(file_count).unwrap_or(usize::MAX) <= MAX_FILE_COUNT,
        "PFS file count is unreasonably large: {file_count}"
    );
    let index_end = u64::from(index_size)
        .checked_add(INDEX_DATA_START as u64)
        .context("PFS index end overflows")?;
    anyhow::ensure!(
        index_end <= archive_size,
        "PFS index extends beyond the archive ({index_end} > {archive_size})"
    );
    Ok((version, index_size, file_count))
}

pub(crate) fn parse_index(data: &[u8], archive_size: u64) -> Result<ParsedIndex> {
    let (version, index_size, file_count) = parse_header(data, archive_size)?;
    let index_end = INDEX_DATA_START
        .checked_add(index_size as usize)
        .context("PFS index end overflows")?;
    anyhow::ensure!(data.len() >= index_end, "PFS index is truncated");

    let mut cursor = ENTRIES_START;
    let mut entries = Vec::with_capacity(file_count as usize);
    for entry_number in 0..file_count {
        let name_size = read_u32_bounded(data, &mut cursor, index_end)? as usize;
        anyhow::ensure!(
            name_size <= MAX_NAME_SIZE,
            "PFS entry {entry_number} has an unreasonably long name"
        );
        let name_end = cursor
            .checked_add(name_size)
            .context("PFS entry name offset overflows")?;
        anyhow::ensure!(
            name_end <= index_end,
            "PFS entry {entry_number} name is truncated"
        );
        let name = std::str::from_utf8(&data[cursor..name_end])
            .with_context(|| format!("PFS entry {entry_number} name is not UTF-8"))?
            .to_owned();
        cursor = name_end;

        let reserved = read_u32_bounded(data, &mut cursor, index_end)?;
        anyhow::ensure!(
            reserved == 0,
            "PFS entry {entry_number} has a non-zero reserved field"
        );
        let offset = read_u32_bounded(data, &mut cursor, index_end)?;
        let size = read_u32_bounded(data, &mut cursor, index_end)?;
        let end = u64::from(offset)
            .checked_add(u64::from(size))
            .context("PFS entry data range overflows")?;
        anyhow::ensure!(
            offset != 0 || size == 0,
            "PFS entry {entry_number} has a zero offset"
        );
        anyhow::ensure!(
            end <= archive_size,
            "PFS entry {entry_number} extends beyond the archive"
        );
        entries.push(RawEntry { name, offset, size });
    }

    Ok(ParsedIndex { version, entries })
}

pub(crate) fn index_file_size(entries: &[(String, u32)]) -> Result<u32> {
    let entries_size = entries.iter().try_fold(0usize, |size, (name, _)| {
        size.checked_add(name.len())
            .and_then(|value| value.checked_add(16))
            .context("PFS index size overflows")
    })?;
    let offset_table_size = entries
        .len()
        .checked_add(1)
        .and_then(|count| count.checked_mul(8))
        .context("PFS offset table size overflows")?;
    let size = 4usize
        .checked_add(entries_size)
        .and_then(|value| value.checked_add(4))
        .and_then(|value| value.checked_add(offset_table_size))
        .and_then(|value| value.checked_add(4))
        .context("PFS index size overflows")?;
    u32::try_from(size).context("PFS index is larger than 4 GiB")
}

pub(crate) fn read_u32(data: &[u8], offset: usize) -> Result<u32> {
    let bytes = data
        .get(offset..offset + 4)
        .context("unexpected end of PFS data")?;
    Ok(u32::from_le_bytes(
        bytes.try_into().expect("four-byte slice"),
    ))
}

fn read_u32_bounded(data: &[u8], cursor: &mut usize, end: usize) -> Result<u32> {
    let next = cursor
        .checked_add(4)
        .context("PFS index cursor overflows")?;
    anyhow::ensure!(next <= end, "PFS index entry is truncated");
    let value = read_u32(data, *cursor)?;
    *cursor = next;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::{Version, parse_header};

    #[test]
    fn rejects_oversized_index_before_allocation() {
        let mut header = b"pf8".to_vec();
        header.extend_from_slice(&u32::MAX.to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        assert!(parse_header(&header, u64::MAX).is_err());
    }

    #[test]
    fn recognizes_all_documented_versions() {
        for (magic, version) in [
            (b"pf2", Version::Pf2),
            (b"pf6", Version::Pf6),
            (b"pf8", Version::Pf8),
        ] {
            let mut header = magic.to_vec();
            header.extend_from_slice(&4_u32.to_le_bytes());
            header.extend_from_slice(&0_u32.to_le_bytes());
            assert_eq!(parse_header(&header, 11).unwrap().0, version);
        }
    }
}
