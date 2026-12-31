use super::Records;
use gsp_core::Session;
use std::{io, path::PathBuf};

const CURRENT: &[u8] = b"GSP5";

pub fn encode(records: &Records) -> io::Result<Vec<u8>> {
    let bytes = postcard::to_stdvec(&(&records.rows, &records.organization));
    Ok([CURRENT, &bytes.map_err(io::Error::other)?].concat())
}

pub fn decode(mut bytes: Vec<u8>) -> io::Result<Records> {
    let mut organization = Default::default();
    let rows = match bytes.get(..4) {
        Some(b"GSP2" | b"GSP3" | b"GSP4" | b"GSP5") => {
            if bytes.starts_with(b"GSP2") {
                // GSP2 had neither the archive set nor activity timestamps.
                bytes.extend([0, 0]);
            }
            if matches!(&bytes[..4], b"GSP2" | b"GSP3") {
                bytes.push(0); // No remembered selection.
            }
            if !bytes.starts_with(CURRENT) {
                bytes.push(0); // No acknowledged turns.
            }
            let rows;
            (rows, organization) = postcard::from_bytes(&bytes[4..]).map_err(io::Error::other)?;
            rows
        }
        Some(b"GSP1") => postcard::from_bytes(&bytes[4..]).map_err(io::Error::other)?,
        _ => postcard::from_bytes::<Vec<(u64, PathBuf, String)>>(&bytes)
            .map_err(io::Error::other)?
            .into_iter()
            .map(|(id, workspace, terminal)| Session {
                id,
                workspace,
                terminal,
                agent: None,
            })
            .collect(),
    };
    Ok(Records { rows, organization })
}

#[cfg(test)]
mod tests {
    use super::*;

    // One session (id 1, workspace "/w", terminal "t1", no agent), as released.
    const ROW: &[u8] = b"\x01\x01\x02/w\x02t1\x00";
    // Renamed to "n" and pinned, in no project, with nothing collapsed.
    const LABELS: &[u8] = b"\x01\x01\x01\x01n\x00\x01\x00\x00";

    #[test]
    fn loads_every_released_format() {
        let unversioned = &ROW[..ROW.len() - 1];
        for (version, extra) in [
            (unversioned, &b""[..]),
            (b"GSP1", b""),
            (b"GSP2", b""),
            // Session 1 is archived and was last active at 5.
            (b"GSP3", b"\x01\x01\x01\x01\x05"),
            (b"GSP4", b"\x01\x01\x01\x01\x05\x01\x01"),
            (b"GSP5", b"\x01\x01\x01\x01\x05\x01\x01\x01\x01\x03\x01"),
        ] {
            let file = match version {
                b"GSP1" => [version, ROW].concat(),
                _ if version == unversioned => version.to_vec(),
                _ => [version, ROW, LABELS, extra].concat(),
            };
            let records = decode(file.clone()).unwrap();
            assert_eq!(
                records.rows(),
                [Session {
                    id: 1,
                    workspace: "/w".into(),
                    terminal: "t1".into(),
                    agent: None,
                }]
            );
            let label = records.label(1);
            let labelled = file.len() > ROW.len() + 4;
            assert_eq!(label.name.as_deref(), labelled.then_some("n"));
            assert_eq!(label.pinned, labelled);
            assert_eq!(records.updated(1), if extra.is_empty() { 0 } else { 5 });
            let unread = version == b"GSP5";
            assert_eq!(records.unread(1), unread);
            if version == CURRENT {
                assert_eq!(encode(&records).unwrap(), file);
            }
        }
        assert!(decode(b"future format".to_vec()).is_err());
    }
}
