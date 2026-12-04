use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use base64::Engine;
use md5::{Digest as Md5Digest, Md5};
use num_bigint::BigUint;
use rand::Rng;
use sha1::Sha1;

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

pub fn md5_hex(value: impl AsRef<[u8]>) -> String {
    hex::encode(Md5::digest(value.as_ref()))
}

pub fn sha1_hex(value: impl AsRef<[u8]>) -> String {
    let mut hasher = Sha1::new();
    hasher.update(value.as_ref());
    hex::encode(hasher.finalize())
}

pub fn aes_cbc_base64(plain: &str, key: &[u8], iv: &[u8]) -> String {
    let encrypted = Aes128CbcEnc::new_from_slices(key, iv)
        .expect("AES key/iv length")
        .encrypt_padded_vec_mut::<Pkcs7>(plain.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(encrypted)
}

/// 网易云 weapi 的 RSA：反转随机密钥后做 modpow，左侧补零到 256 位。
pub fn rsa_hex(secret_reversed: &str, exponent_hex: &str, modulus_hex: &str) -> String {
    let message = BigUint::from_bytes_be(secret_reversed.as_bytes());
    let exponent = BigUint::parse_bytes(exponent_hex.as_bytes(), 16).expect("rsa exponent");
    let modulus = BigUint::parse_bytes(modulus_hex.as_bytes(), 16).expect("rsa modulus");
    let encrypted = message.modpow(&exponent, &modulus);
    format!("{:0>256}", encrypted.to_str_radix(16))
}

pub fn random_ascii(len: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}

pub fn random_numeric(len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| char::from(b'0' + rng.gen_range(0..10u8)))
        .collect()
}

pub fn url_encode(value: &str) -> String {
    urlencoding::encode(value).into_owned()
}

pub fn form_body(params: &[(String, String)]) -> String {
    params
        .iter()
        .map(|(key, value)| format!("{}={}", url_encode(key), url_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_known_vectors() {
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(sha1_hex("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }
}
