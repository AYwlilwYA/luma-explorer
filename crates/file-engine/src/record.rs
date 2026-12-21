use crate::Error;

pub(crate) const DIRECTORY: u32 = 0x10;
pub(crate) const REPARSE_POINT: u32 = 0x400;
pub(crate) const FILE_DELETE: u32 = 0x200;
pub(crate) const RENAME_OLD: u32 = 0x1000;
pub(crate) const RENAME_NEW: u32 = 0x2000;
pub(crate) const HARD_LINK_CHANGE: u32 = 0x10000;

const HEADER_SIZE: usize = 60;

#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub id: u64,
    pub parent: u64,
    pub name: Vec<u16>,
    pub attributes: u32,
    pub reason: u32,
}

pub(crate) fn is_root(id: u64) -> bool {
    id & 0x0000_ffff_ffff_ffff == 5
}

pub(crate) fn read_le<const N: usize>(buffer: &[u8], offset: usize) -> Result<[u8; N], Error> {
    buffer
        .get(offset..offset + N)
        .and_then(|field| field.try_into().ok())
        .ok_or(Error::InvalidRecord)
}

pub(crate) fn decode_v2(buffer: &[u8]) -> Result<Record, Error> {
    let length = u32::from_le_bytes(read_le(buffer, 0)?) as usize;
    let major_version = u16::from_le_bytes(read_le(buffer, 4)?);
    if major_version != 2
        || length < HEADER_SIZE
        || !length.is_multiple_of(8)
        || length > buffer.len()
    {
        return Err(Error::InvalidRecord);
    }

    let name_len = usize::from(u16::from_le_bytes(read_le(buffer, 56)?));
    let offset = usize::from(u16::from_le_bytes(read_le(buffer, 58)?));
    if offset < HEADER_SIZE
        || !offset.is_multiple_of(2)
        || !name_len.is_multiple_of(2)
        || offset + name_len > length
    {
        return Err(Error::InvalidRecord);
    }

    Ok(Record {
        id: u64::from_le_bytes(read_le(buffer, 8)?),
        parent: u64::from_le_bytes(read_le(buffer, 16)?),
        reason: u32::from_le_bytes(read_le(buffer, 40)?),
        attributes: u32::from_le_bytes(read_le(buffer, 52)?),
        name: buffer[offset..offset + name_len]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect(),
    })
}

#[cfg(windows)]
pub(crate) fn visit_records(
    mut buffer: &[u8],
    visit: &mut impl FnMut(&Record) -> Result<(), Error>,
) -> Result<(), Error> {
    while !buffer.is_empty() {
        let length = u32::from_le_bytes(read_le(buffer, 0)?) as usize;
        let record = decode_v2(buffer)?;
        visit(&record)?;
        buffer = &buffer[length..];
    }
    Ok(())
}
