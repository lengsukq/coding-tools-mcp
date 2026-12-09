//! Authenticated, bounded, directional records over a single signed LAN upgrade.
//! Keys are derived from the existing paired secret and the unique signed handshake.
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use std::io::{self, ErrorKind};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const CHUNK: usize = 16 * 1024;
const TAG: usize = 16;

pub(super) fn key(secret: &str, transcript: &str, direction: &str) -> [u8; 32] {
    crate::lan_peer::crypto::hmac_sha256(
        secret.as_bytes(),
        format!("ctm-port-stream-v1\n{direction}\n{transcript}").as_bytes(),
    )
}

fn cipher(key: [u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).expect("32-byte key"))
}

fn nonce(counter: u64) -> Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&counter.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid encrypted port stream")
}

async fn seal(
    mut source: impl AsyncRead + Unpin,
    mut dest: impl AsyncWrite + Unpin,
    key: [u8; 32],
) -> io::Result<()> {
    let cipher = cipher(key);
    let mut buf = vec![0; CHUNK];
    let mut counter = 0u64;
    loop {
        let n = source.read(&mut buf).await?;
        let mut record = buf[..n].to_vec();
        let len = ((n + TAG) as u32).to_be_bytes();
        cipher
            .seal_in_place_append_tag(nonce(counter), Aad::from(&len), &mut record)
            .map_err(|_| invalid())?;
        dest.write_all(&len).await?;
        dest.write_all(&record).await?;
        dest.flush().await?;
        if n == 0 {
            return dest.shutdown().await;
        }
        counter = counter.checked_add(1).ok_or_else(invalid)?;
    }
}

async fn open(
    mut source: impl AsyncRead + Unpin,
    mut dest: impl AsyncWrite + Unpin,
    key: [u8; 32],
) -> io::Result<()> {
    let cipher = cipher(key);
    let mut counter = 0u64;
    loop {
        let mut len = [0; 4];
        source.read_exact(&mut len).await?;
        let n = u32::from_be_bytes(len) as usize;
        if !(TAG..=CHUNK + TAG).contains(&n) {
            return Err(invalid());
        }
        let mut record = vec![0; n];
        source.read_exact(&mut record).await?;
        let plain = cipher
            .open_in_place(nonce(counter), Aad::from(&len), &mut record)
            .map_err(|_| invalid())?;
        if plain.is_empty() {
            return dest.shutdown().await;
        }
        dest.write_all(plain).await?;
        dest.flush().await?;
        counter = counter.checked_add(1).ok_or_else(invalid)?;
    }
}

/// Use separate keys for each direction and authenticated EOF records.
pub(super) async fn bridge<A, B>(
    plain: A,
    wire: B,
    send: [u8; 32],
    receive: [u8; 32],
) -> io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let (pr, pw) = tokio::io::split(plain);
    let (wr, ww) = tokio::io::split(wire);
    tokio::try_join!(seal(pr, ww, send), open(wr, pw, receive))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn encrypted_stream_roundtrip_and_half_close() {
        let (mut client, a) = tokio::io::duplex(65536);
        let (b, mut server) = tokio::io::duplex(65536);
        let (wire_a, wire_b) = tokio::io::duplex(65536);
        let send = key("pair-secret", "transcript", "source");
        let recv = key("pair-secret", "transcript", "target");
        assert_ne!(send, recv);
        let t1 = tokio::spawn(bridge(a, wire_a, send, recv));
        let t2 = tokio::spawn(bridge(b, wire_b, recv, send));
        let client_task = async {
            client.write_all(&vec![7; 40000]).await.unwrap();
            client.shutdown().await.unwrap();
            let mut reply = Vec::new();
            client.read_to_end(&mut reply).await.unwrap();
            assert_eq!(reply, b"reply");
        };
        let server_task = async {
            let mut data = Vec::new();
            server.read_to_end(&mut data).await.unwrap();
            assert_eq!(data, vec![7; 40000]);
            server.write_all(b"reply").await.unwrap();
            server.shutdown().await.unwrap();
        };
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            tokio::join!(client_task, server_task);
            t1.await.unwrap().unwrap();
            t2.await.unwrap().unwrap();
        })
        .await
        .unwrap();
    }
    #[tokio::test]
    async fn rejects_corrupted_records_and_unbounded_sizes() {
        let (mut wire, reader) = tokio::io::duplex(64);
        let (writer, _dest) = tokio::io::duplex(64);
        wire.write_all(&16u32.to_be_bytes()).await.unwrap();
        wire.write_all(&[0; 16]).await.unwrap();
        assert!(open(reader, writer, [9; 32]).await.is_err());
        let (mut wire, reader) = tokio::io::duplex(64);
        let (writer, _dest) = tokio::io::duplex(64);
        wire.write_all(&u32::MAX.to_be_bytes()).await.unwrap();
        assert!(open(reader, writer, [9; 32]).await.is_err());
    }
}
