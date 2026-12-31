use super::Records;
use std::io;

const CURRENT: &[u8] = b"GSP8";

pub fn encode(records: &Records) -> io::Result<Vec<u8>> {
    let bytes = postcard::to_stdvec(&(&records.rows, &records.organization));
    Ok([CURRENT, &bytes.map_err(io::Error::other)?].concat())
}

pub fn decode(bytes: &[u8]) -> io::Result<Option<Records>> {
    let Some(payload) = bytes.strip_prefix(CURRENT) else {
        return Ok(None);
    };
    let (rows, organization) = postcard::from_bytes(payload).map_err(io::Error::other)?;
    Ok(Some(Records { rows, organization }))
}
