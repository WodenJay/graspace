use super::Records;
use crate::storage;
use std::io;

const CURRENT: &[u8] = b"GSP12";

pub fn encode(records: &Records) -> io::Result<Vec<u8>> {
    storage::encode(CURRENT, &(&records.rows, &records.organization))
}

pub fn decode(bytes: &[u8]) -> io::Result<Records> {
    let (rows, organization) = if let Some(payload) = bytes.strip_prefix(b"GSP11") {
        super::Organization::convert(payload)?
    } else {
        storage::decode(
            bytes
                .strip_prefix(CURRENT)
                .ok_or(io::ErrorKind::InvalidData)?,
        )?
    };
    Ok(Records {
        rows,
        organization: organization.restore(),
    })
}
