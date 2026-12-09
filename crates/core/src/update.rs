use crate::{net::{endpoint, parse_list, Server}, Result};
use ed25519_dalek::{Signature, VerifyingKey};
use reqwest::Client;
use serde::Deserialize;

const MAX_PAYLOAD: usize = 512 * 1024;
const MAX_ENVELOPE: usize = 2 * MAX_PAYLOAD + 2048;

#[derive(Deserialize)]
struct Envelope {
    payload_hex: String,
    signature_hex: String,
}

#[derive(Deserialize)]
struct Revision {
    revision: u64,
}

pub struct SignedList {
    pub revision: u64,
    pub servers: Vec<Server>,
}

fn decode(value: &str, max: usize) -> Result<Vec<u8>> {
    let bytes = value.as_bytes();
    if bytes.len() % 2 != 0 || bytes.len() / 2 > max {
        return Err("Invalid hex size".into());
    }
    bytes.chunks_exact(2).map(|pair| {
        let high = (pair[0] as char).to_digit(16).ok_or("Invalid hex digit")?;
        let low = (pair[1] as char).to_digit(16).ok_or("Invalid hex digit")?;
        Ok((high * 16 + low) as u8)
    }).collect()
}

pub fn validate_key(key: &str) -> Result<VerifyingKey> {
    let raw: [u8; 32] = decode(key.trim(), 32)?.try_into().map_err(|_| "Enter a 32-byte Ed25519 public key in hex")?;
    Ok(VerifyingKey::from_bytes(&raw)?)
}

pub fn verify(bytes: &[u8], key: &str) -> Result<SignedList> {
    if bytes.len() > MAX_ENVELOPE {
        return Err("Remote list exceeds the size limit".into());
    }
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    let payload = decode(&envelope.payload_hex, MAX_PAYLOAD)?;
    let signature = Signature::from_slice(&decode(&envelope.signature_hex, 64)?)?;
    validate_key(key)?.verify_strict(&payload, &signature)?;
    let revision: Revision = serde_json::from_slice(&payload)?;
    if revision.revision == 0 {
        return Err("Remote list revision must be positive".into());
    }
    Ok(SignedList { revision: revision.revision, servers: parse_list(&payload)? })
}

pub async fn fetch(client: &Client, url: &str, public_key: &str) -> Result<(String, SignedList)> {
    let url = endpoint(url)?;
    if url.scheme() != "https" {
        return Err("Remote list updates require an HTTPS URL".into());
    }
    let mut response = client.get(url).send().await?.error_for_status()?;
    if !response.status().is_success() {
        return Err("Remote list server returned an unexpected HTTP status".into());
    }
    if response.content_length().is_some_and(|n| n > MAX_ENVELOPE as u64) {
        return Err("Remote list exceeds the size limit".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > MAX_ENVELOPE - bytes.len() {
            return Err("Remote list exceeds the size limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let verified = verify(&bytes, public_key)?;
    Ok((String::from_utf8(bytes)?, verified))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write;
        let mut text = String::new();
        for byte in bytes {
            write!(text, "{byte:02x}").unwrap();
        }
        text
    }

    #[test]
    fn rejects_changed_payload_and_accepts_valid_signed_revision() {
        let signing = SigningKey::from_bytes(&[7; 32]);
        let key = hex(signing.verifying_key().as_bytes());
        let payload = br#"{"version":1,"revision":3,"servers":[{"title":"Example","url":"https://example.org","cat":"M"}]}"#;
        let signature = hex(&signing.sign(payload).to_bytes());
        let encode = |payload: &[u8]| serde_json::json!({
            "payload_hex": hex(payload),
            "signature_hex": signature.clone(),
        }).to_string();
        let result = verify(encode(payload).as_bytes(), &key).unwrap();
        assert_eq!(result.revision, 3);
        assert_eq!(result.servers.len(), 1);
        let mut changed = payload.to_vec();
        changed[0] = b' ';
        assert!(verify(encode(&changed).as_bytes(), &key).is_err());
    }
}
