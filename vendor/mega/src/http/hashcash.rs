//! Answers the proof of work MEGA asks for with status 402 before some
//! requests. Added by LTF Folder Sync, see LTF-CHANGES.md.

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

const COPIES: usize = 262_144;
const SLOT: usize = 48;

/// The value of the `X-Hashcash` header that answers `challenge`.
pub(crate) fn solve(challenge: &str) -> Option<String> {
    let parts: Vec<&str> = challenge.trim().split(':').collect();
    let [version, easiness, _, token] = parts.as_slice() else {
        return None;
    };
    let easiness: u32 = easiness.parse().ok().filter(|value| *value <= 255)?;
    if *version != "1" {
        return None;
    }
    let bytes = BASE64_URL_SAFE_NO_PAD.decode(token).ok()?;
    if bytes.is_empty() || bytes.len() > SLOT {
        return None;
    }
    let threshold = u64::from(((easiness & 63) << 1) + 1) << ((easiness >> 6) * 7 + 3);

    let mut buffer = vec![0u8; 4 + COPIES * SLOT];
    for slot in buffer[4..].chunks_exact_mut(SLOT) {
        slot[..bytes.len()].copy_from_slice(&bytes);
    }
    // Half of the processor, as the user is working on it.
    let threads = std::thread::available_parallelism().map_or(1, |count| (count.get() as u32 / 2).clamp(1, 16));
    let found = std::sync::Mutex::new(None::<u32>);
    std::thread::scope(|scope| {
        for first in 0..threads {
            let (mut buffer, found) = (buffer.clone(), &found);
            scope.spawn(move || {
                for attempt in (first..=u32::MAX).step_by(threads as usize) {
                    if found.lock().unwrap().is_some() {
                        return;
                    }
                    buffer[..4].copy_from_slice(&attempt.to_le_bytes());
                    let hash = Sha256::digest(&buffer);
                    let value = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
                    if u64::from(value) <= threshold {
                        *found.lock().unwrap() = Some(attempt);
                    }
                }
            });
        }
    });
    let answer = found.into_inner().unwrap()?;
    Some(format!("1:{token}:{}", BASE64_URL_SAFE_NO_PAD.encode(answer.to_le_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_have_the_right_form_and_others_are_refused() {
        let token = BASE64_URL_SAFE_NO_PAD.encode([7u8; 48]);
        let answer = solve(&format!("1:255:1700000000:{token}")).unwrap();
        assert!(answer.starts_with(&format!("1:{token}:")));
        assert!(solve("2:180:1:abcd").is_none());
        assert!(solve("nonsense").is_none());
    }
}