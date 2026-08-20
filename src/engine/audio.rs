use lewton::inside_ogg::OggStreamReader;
use std::io::{BufReader, Cursor};

const QUAD_SND_SAMPLE_RATE: u32 = 44_100;

pub(super) fn prepare_sound_for_quad_snd(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = OggStreamReader::new(BufReader::new(Cursor::new(bytes))).ok()?;
    let channels = u16::from(reader.ident_hdr.audio_channels);
    let source_rate = reader.ident_hdr.audio_sample_rate;
    if source_rate == QUAD_SND_SAMPLE_RATE {
        return None;
    }
    if !(1..=2).contains(&channels) || source_rate == 0 {
        return None;
    }

    let mut source = Vec::new();
    while let Some(packet) = reader.read_dec_packet_itl().ok()? {
        source.extend(packet);
    }
    if source.is_empty() {
        return None;
    }

    let channels_usize = usize::from(channels);
    let source_frames = source.len() / channels_usize;
    let output_frames = ((source_frames as u64 * u64::from(QUAD_SND_SAMPLE_RATE)
        + u64::from(source_rate) / 2)
        / u64::from(source_rate)) as usize;
    let mut output = Vec::with_capacity(output_frames * channels_usize);

    for output_frame in 0..output_frames {
        let source_position =
            output_frame as f64 * f64::from(source_rate) / f64::from(QUAD_SND_SAMPLE_RATE);
        let first_frame = (source_position.floor() as usize).min(source_frames - 1);
        let second_frame = (first_frame + 1).min(source_frames - 1);
        let fraction = (source_position - first_frame as f64) as f32;
        for channel in 0..channels_usize {
            let first = f32::from(source[first_frame * channels_usize + channel]);
            let second = f32::from(source[second_frame * channels_usize + channel]);
            output.push((first + (second - first) * fraction).round() as i16);
        }
    }

    pcm16_wav(channels, QUAD_SND_SAMPLE_RATE, &output)
}

fn pcm16_wav(channels: u16, sample_rate: u32, samples: &[i16]) -> Option<Vec<u8>> {
    let data_size = u32::try_from(samples.len().checked_mul(2)?).ok()?;
    let block_align = channels.checked_mul(2)?;
    let byte_rate = sample_rate.checked_mul(u32::from(block_align))?;
    let riff_size = 36_u32.checked_add(data_size)?;
    let mut wav = Vec::with_capacity(44 + data_size as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    Some(wav)
}

pub(super) fn ogg_duration(bytes: &[u8]) -> Option<f64> {
    let mut reader = OggStreamReader::new(BufReader::new(Cursor::new(bytes))).ok()?;
    let channels = u64::from(reader.ident_hdr.audio_channels);
    let sample_rate = u64::from(reader.ident_hdr.audio_sample_rate);
    let mut samples = 0_u64;
    while let Some(packet) = reader.read_dec_packet_itl().ok()? {
        samples = samples.saturating_add(packet.len() as u64);
    }
    Some(samples as f64 / (channels * sample_rate) as f64)
}

#[cfg(test)]
mod tests {
    use super::pcm16_wav;

    #[test]
    fn writes_pcm16_wav_header_and_samples() {
        let wav = pcm16_wav(1, 44_100, &[-32_768, 0, 32_767]).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(&wav[44..], &[0, 128, 0, 0, 255, 127]);
    }
}
