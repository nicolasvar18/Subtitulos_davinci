//! Reads files that ffmpeg and Apple's encoders made from a known signal, and checks
//! that every sound is where it was.

mod signal;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use audio_input::{AudioError, Info, Reader, convert_to_wav, loudness};
use signal::{compare, signal};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

fn read(path: &Path) -> Result<(Info, Vec<f32>), AudioError> {
    let mut reader = Reader::open(path)?;
    let mut samples = Vec::new();
    while reader.read(&mut samples)? {}
    Ok((reader.info().clone(), samples))
}

/// The sound in the files, starting `late` seconds after their picture.
fn long(late: f64) -> Vec<f32> {
    signal(1.0 + late, &[0.1 + late, 0.62 + late])
}

fn check(name: &str, original: &[f32]) -> Info {
    let (info, samples) = read(&data(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
    let found = compare(&samples, original);
    let start = found.milliseconds;
    assert!(start.abs() < 1.0, "{name}: {start:.3} ms late");
    assert!(found.likeness > 0.9, "{name}: likeness {:.4}", found.likeness);
    assert!((0.9..1.1).contains(&found.level), "{name}: level {:.3}", found.level);
    // Encoders fill up their last packet, 60 ms at most.
    let longer = samples.len() as f64 / 16_000.0 - original.len() as f64 / 16_000.0;
    assert!((-0.001..0.06).contains(&longer), "{name}: {longer:.4} s longer");
    info
}

#[test]
fn compressed_sound_is_on_time() {
    for name in [
        "lame.mp3",
        "fragments-aac.mp4",
        "opus.mp4",
        "opus.ogg",
        "opus.webm",
        "vorbis.ogg",
        "flac.flac",
        "adpcm.wav",
        "apple-aac.m4a",
        "apple-he-aac.m4a",
        "apple-alac.m4a",
        "apple-aac.caf",
    ] {
        check(name, &long(0.0));
    }
}

#[test]
fn uncompressed_sound_is_on_time() {
    let short = signal(0.2, &[0.1]);
    for (name, codec, channels) in [
        ("three-channels-24-bit.mov", "PCM 24-bit", 3),
        ("big-endian.mov", "PCM 16-bit", 1),
        ("float.mp4", "PCM 32-bit float", 1),
    ] {
        let info = check(name, &short);
        assert_eq!((info.codec.as_str(), info.channels, info.rate), (codec, channels, 16_000), "{name}");
    }
    check("24-bit.aiff", &short);
}

#[test]
fn sound_that_starts_after_the_picture_stays_there() {
    for name in ["late-aac.mp4", "late-aac.mkv"] {
        check(name, &long(0.5));
    }
}

/// A Matroska file with four packets of 20 ms in each block, and only the block has a
/// time. ffmpeg doesn't make them; mkvmerge does.
fn laced(samples: &[i16]) -> Vec<u8> {
    let element = |id: &[u8], data: &[u8]| {
        let length = (data.len() as u64 | 1 << 56).to_be_bytes();
        [id, &length, data].concat()
    };
    let sound = [
        element(&[0xB5], &16_000f64.to_be_bytes()),
        element(&[0x9F], &[1]),
        element(&[0x62, 0x64], &[16]),
    ];
    let track = [
        element(&[0xD7], &[1]),
        element(&[0x73, 0xC5], &[1]),
        element(&[0x83], &[2]),
        element(&[0x86], b"A_PCM/INT/LIT"),
        element(&[0xE1], &sound.concat()),
    ];
    let blocks = samples.chunks(4 * 320).enumerate().map(|(index, block)| {
        assert_eq!(block.len(), 4 * 320);
        // Track 1, its time in milliseconds, packets of the same size, and three more
        // after the first.
        let mut data = vec![0x81, 0, 0, 0x84, 3];
        data[1..3].copy_from_slice(&(80 * index as i16).to_be_bytes());
        data.extend(block.iter().flat_map(|sample| sample.to_le_bytes()));
        element(&[0xA3], &data)
    });
    let cluster = [element(&[0xE7], &[0]), blocks.collect::<Vec<_>>().concat()];
    let about = [
        element(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()),
        element(&[0x4D, 0x80], b"test"),
        element(&[0x57, 0x41], b"test"),
    ];
    let segment = [
        element(&[0x15, 0x49, 0xA9, 0x66], &about.concat()),
        element(&[0x16, 0x54, 0xAE, 0x6B], &element(&[0xAE], &track.concat())),
        element(&[0x1F, 0x43, 0xB6, 0x75], &cluster.concat()),
    ];
    let header = [element(&[0x42, 0x82], b"matroska"), element(&[0x42, 0x87], &[4]), element(&[0x42, 0x85], &[2])];
    [element(&[0x1A, 0x45, 0xDF, 0xA3], &header.concat()), element(&[0x18, 0x53, 0x80, 0x67], &segment.concat())]
        .concat()
}

#[test]
fn packets_that_share_a_time_follow_one_another() {
    let original: Vec<i16> = signal(0.96, &[0.1, 0.62]).iter().map(|s| (s * 32_767.0) as i16).collect();
    let mut file = tempfile::Builder::new().suffix(".mkv").tempfile().unwrap();
    file.write_all(&laced(&original)).unwrap();
    let (_, samples) = read(file.path()).unwrap();
    assert_eq!(samples.len(), original.len());
    assert!(samples.iter().zip(&original).all(|(a, b)| (a * 32_768.0 - f32::from(*b)).abs() < 1.0));
}

/// Live streams count from when they went on the air.
#[test]
fn a_recording_of_a_live_stream_starts_at_zero() {
    let mut bytes = fs::read(data("fragments-aac.mp4")).unwrap();
    let times: Vec<usize> = (4..bytes.len()).filter(|at| bytes[*at - 4..*at] == *b"tfdt").collect();
    assert!(times.len() > 1);
    for at in times {
        assert_eq!(bytes[at], 1, "64-bit times");
        let time: &mut [u8; 8] = (&mut bytes[at + 4..at + 12]).try_into().unwrap();
        *time = (u64::from_be_bytes(*time) + 100 * 3_600 * 48_000).to_be_bytes();
    }
    let mut file = tempfile::Builder::new().suffix(".mp4").tempfile().unwrap();
    file.write_all(&bytes).unwrap();
    assert_eq!(read(file.path()).unwrap().1, read(&data("fragments-aac.mp4")).unwrap().1);
}

#[test]
fn names_what_it_cannot_read() {
    let folder = tempfile::tempdir().unwrap();
    let code = |path: &Path| read(path).unwrap_err().code();
    assert_eq!(code(&data("dolby.mkv")), "audio_not_supported");
    assert_eq!(code(&folder.path().join("missing.wav")), "audio_not_found");
    for (name, content, expected) in [
        ("empty.wav", &b""[..], "audio_not_supported"),
        ("notes.txt", b"Not a recording at all.", "audio_not_supported"),
        // A video in a container this can't read, which could look like MP3 further on.
        ("video.avi", b"RIFF\x40\0\0\0AVI LIST\xFF\xFB\x90\x64", "audio_not_supported"),
        ("noise.mp3", &[0x55; 4_000], "audio_not_supported"),
        // A recording that the camera didn't get to finish.
        (
            "unfinished.mp4",
            b"\0\0\0\x14ftypisom\0\0\0\0isom\0\0\0\x10mdat\x21\0\x03\x40\x68\x1c\x05\x06",
            "audio_damaged",
        ),
    ] {
        let path = folder.path().join(name);
        fs::write(&path, content).unwrap();
        assert_eq!(code(&path), expected, "{name}");
    }
}

#[test]
fn a_file_that_was_cut_off_is_read_to_there() {
    let folder = tempfile::tempdir().unwrap();
    for (name, whole) in [("lame.mp3", 1.0), ("flac.flac", 1.0), ("big-endian.mov", 0.2)] {
        let bytes = fs::read(data(name)).unwrap();
        let path = folder.path().join(name);
        fs::write(&path, &bytes[..bytes.len() * 4 / 5]).unwrap();
        // The index of this one is at its end.
        if name == "big-endian.mov" {
            assert_eq!(read(&path).unwrap_err().code(), "audio_damaged");
            continue;
        }
        let (_, samples) = read(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        let seconds = samples.len() as f64 / 16_000.0;
        assert!(seconds > 0.1 && seconds < whole, "{name}: {seconds} s");
    }
}

#[test]
fn damaged_packets_do_not_move_the_rest() {
    let mut bytes = fs::read(data("apple-aac.m4a")).unwrap();
    let sound = bytes.windows(4).position(|name| name == b"mdat").unwrap() + 4;
    let size = u32::from_be_bytes(bytes[sound - 8..sound - 4].try_into().unwrap()) as usize;
    bytes[sound + size / 3..][..200].fill(0xFF);
    let mut file = tempfile::Builder::new().suffix(".m4a").tempfile().unwrap();
    file.write_all(&bytes).unwrap();

    let (_, samples) = read(file.path()).unwrap();
    let (_, undamaged) = read(&data("apple-aac.m4a")).unwrap();
    assert_ne!(samples, undamaged);
    assert_eq!(samples.len(), undamaged.len());
    // The second tone, which comes after the damage.
    let second = compare(&samples[9_000..], &long(0.0)[9_000..]);
    assert!(second.milliseconds.abs() < 0.1 && second.likeness > 0.95, "{:.3} ms", second.milliseconds);
}

#[test]
fn saves_16_khz_mono() {
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("prepared.wav");
    let mut steps = Vec::new();
    let summary = convert_to_wav(&data("apple-alac.m4a"), &output, &mut |done| {
        steps.push(done);
        true
    })
    .unwrap();
    assert_eq!(summary.seconds, 1.0);
    assert!((summary.peak - 0.5).abs() < 0.02, "{}", summary.peak);
    assert!(steps.is_sorted() && *steps.last().unwrap() > 0.9, "{steps:?}");

    let bytes = fs::read(&output).unwrap();
    assert_eq!(bytes.len(), 44 + 32_000);
    assert_eq!(bytes[4..8], (36 + 32_000_u32).to_le_bytes());
    assert_eq!(bytes[40..44], 32_000_u32.to_le_bytes());
    let (info, samples) = read(&output).unwrap();
    assert_eq!((info.rate, info.channels, info.codec.as_str()), (16_000, 1, "PCM 16-bit"));
    assert!(compare(&samples, &long(0.0)).milliseconds.abs() < 0.01);
}

#[test]
fn leaves_nothing_behind_when_it_stops() {
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("prepared.wav");
    let cancelled = convert_to_wav(&data("flac.flac"), &output, &mut |_| false).unwrap_err();
    assert_eq!(cancelled.code(), "cancelled");
    assert!(!output.exists());
    let missing =
        convert_to_wav(&data("flac.flac"), &folder.path().join("no/folder.wav"), &mut |_| true).unwrap_err();
    assert_eq!(missing.code(), "audio_not_saved");
}

#[test]
fn draws_the_waveform() {
    let bars = loudness(&data("flac.flac"), 20).unwrap();
    assert_eq!(bars.len(), 20);
    let loud: Vec<usize> = (0..20).filter(|bar| bars[*bar] > 0.2).collect();
    // The tones last from 0.1 to 0.18 s and from 0.62 to 0.7 s.
    assert_eq!(loud, [2, 3, 12, 13]);
    assert_eq!(bars.iter().copied().fold(0.0, f32::max), 1.0);
    // More bars than there is sound for.
    assert_eq!(loudness(&data("big-endian.mov"), 2_000).unwrap().len(), 2_000);
}
