use sha1::{Digest, Sha1};

pub(crate) const KEY_SIZE: usize = 20;

pub(crate) fn derive_key(index_data: &[u8]) -> [u8; KEY_SIZE] {
    Sha1::digest(index_data).into()
}

pub(crate) fn xor_at(mut data: &mut [u8], key: &[u8; KEY_SIZE], file_offset: u64) {
    let key_offset = (file_offset % KEY_SIZE as u64) as usize;
    if key_offset != 0 {
        let prefix_len = data.len().min(KEY_SIZE - key_offset);
        let (prefix, remaining) = data.split_at_mut(prefix_len);
        xor_with_key(prefix, &key[key_offset..]);
        data = remaining;
    }

    let mut chunks = data.chunks_exact_mut(KEY_SIZE);
    for chunk in &mut chunks {
        xor_with_key(chunk, key);
    }
    xor_with_key(chunks.into_remainder(), key);
}

#[inline]
fn xor_with_key(data: &mut [u8], key: &[u8]) {
    for (byte, key_byte) in data.iter_mut().zip(key) {
        *byte ^= *key_byte;
    }
}

#[cfg(test)]
mod tests {
    use super::{derive_key, xor_at};

    #[test]
    fn xor_is_symmetric_and_chunk_independent() {
        let key = derive_key(b"index");
        let original = (0_u8..100).collect::<Vec<_>>();
        let mut whole = original.clone();
        xor_at(&mut whole, &key, 0);

        let mut chunked = original.clone();
        xor_at(&mut chunked[..37], &key, 0);
        xor_at(&mut chunked[37..], &key, 37);
        assert_eq!(whole, chunked);

        xor_at(&mut whole, &key, 0);
        assert_eq!(whole, original);
    }
}
