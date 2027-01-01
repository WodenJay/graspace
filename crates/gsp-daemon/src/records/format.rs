use super::Records;
use crate::storage;
use std::io;

const CURRENT: &[u8] = b"GSP11";

pub fn encode(records: &Records) -> io::Result<Vec<u8>> {
    storage::encode(CURRENT, &(&records.rows, &records.organization))
}

pub fn decode(bytes: &[u8]) -> io::Result<Records> {
    let payload = bytes
        .strip_prefix(CURRENT)
        .ok_or(io::ErrorKind::InvalidData)?;
    let (rows, organization) = storage::decode(payload)?;
    Ok(Records { rows, organization })
}
