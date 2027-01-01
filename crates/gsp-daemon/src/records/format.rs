use super::Records;
use std::io;

pub(crate) const CURRENT: &str = "GSP10";

pub fn encode(records: &Records) -> io::Result<Vec<u8>> {
    let bytes = postcard::to_stdvec(&(&records.rows, &records.organization));
    Ok([CURRENT.as_bytes(), &bytes.map_err(io::Error::other)?].concat())
}

pub fn decode(bytes: &[u8]) -> io::Result<Option<Records>> {
    let Some(payload) = bytes.strip_prefix(CURRENT.as_bytes()) else {
        return Ok(None);
    };
    let (rows, organization) = postcard::from_bytes(payload).map_err(io::Error::other)?;
    Ok(Some(Records { rows, organization }))
}
