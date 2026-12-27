//! What a profile is encrypted with. A PIN is short, so it never encrypts anything but the key, and trying one takes a while.
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    ChaCha20Poly1305, Key as CipherKey, KeyInit, Nonce,
    aead::{Aead, array::Array},
};
use serde::{Deserialize, Serialize};

const LENGTH: usize = 32;
/// About half a second.
const MEMORY_KIB: u32 = 256 << 10;
const PASSES: u32 = 4;

#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; LENGTH]);
impl Key {
    pub fn random() -> Self {
        Self(rand::random())
    }
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self(bytes.try_into().ok()?))
    }
    /// As SQLCipher takes it: the key itself, not something to make one from.
    pub fn for_sql(&self) -> String {
        let hex: String = self.0.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("x'{hex}'")
    }
}

/// A key that only the right PIN brings out again.
#[derive(Clone, Serialize, Deserialize)]
pub struct Wrapped {
    salt: [u8; 16],
    nonce: [u8; 12],
    key: Vec<u8>,
    // Kept beside it, so that they can be raised for new ones
    memory_kib: u32,
    passes: u32,
}
impl Wrapped {
    pub fn new(key: &Key, pin: &str) -> Option<Self> {
        let mut this = Self { salt: rand::random(), nonce: rand::random(), key: vec![], memory_kib: MEMORY_KIB, passes: PASSES };
        this.key = this.cipher(pin)?.encrypt(&this.nonce(), key.0.as_slice()).ok()?;
        Some(this)
    }
    /// None if the PIN is wrong.
    pub fn open(&self, pin: &str) -> Option<Key> {
        let key = self.cipher(pin)?.decrypt(&self.nonce(), self.key.as_slice()).ok()?;
        Some(Key(key.try_into().ok()?))
    }
    fn nonce(&self) -> Nonce {
        Array(self.nonce)
    }
    fn cipher(&self, pin: &str) -> Option<ChaCha20Poly1305> {
        let mut made = [0; LENGTH];
        let params = Params::new(self.memory_kib, self.passes, 1, Some(LENGTH)).ok()?;
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(pin.as_bytes(), &self.salt, &mut made).ok()?;
        Some(ChaCha20Poly1305::new(&CipherKey::from(made)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_pin_opens_a_key() {
        let key = Key::random();
        let wrapped = Wrapped::new(&key, "2580").unwrap();
        let began = std::time::Instant::now();
        assert!(wrapped.open("2580").is_some_and(|opened| opened == key));
        eprintln!("one guess takes {:?}", began.elapsed());
        assert!(wrapped.open("2581").is_none() && wrapped.open("").is_none());
        let read: Wrapped = serde_json::from_slice(&serde_json::to_vec(&wrapped).unwrap()).unwrap();
        assert!(read.open("2580").is_some_and(|opened| opened == key));
        assert!(Wrapped::new(&key, "2580").unwrap().key != wrapped.key, "each has its own salt");
    }
}
