use soul_lyrics::{decode, load, parse, timestamp, MAX_BYTES};
#[test]
fn timestamp_precisions_and_invalid_values() {
    assert_eq!(timestamp("01:02.3"), Some(62300));
    assert_eq!(timestamp("01:02.03"), Some(62030));
    assert_eq!(timestamp("01:02.003"), Some(62003));
    assert_eq!(timestamp("01:02:03.004"), Some(3723004));
    for s in [
        "a:02",
        "01:99",
        "1:2.3456",
        "-1:00",
        "1:99:00",
        "999999999999999999999:00",
    ] {
        assert_eq!(timestamp(s), None);
    }
}
#[test]
fn multiple_stamps_sort_and_translation_grouping() {
    let d = parse(
        "[00:03.00]third\n[00:01.20][00:02.20]hello\n[00:01.20]你好\n[00:04.00]\n[offset:250]",
    )
    .unwrap();
    assert_eq!(
        d.lines.iter().map(|l| l.start_ms).collect::<Vec<_>>(),
        vec![1200, 1200, 2200, 3000, 4000]
    );
    assert_eq!(d.lines[0].text, "hello");
    assert_eq!(d.lines[1].text, "你好");
    assert_eq!(d.offset_ms, 250);
    assert_eq!(d.lines[4].text, "");
}
#[test]
fn enhanced_words_and_repeated_timestamps() {
    let d = parse("[00:01.00][00:03.00]<00:01.00>你<00:01.50>好").unwrap();
    assert_eq!(d.lines[0].text, "你好");
    assert_eq!(d.lines[0].words[1].start_ms, 1500);
    assert_eq!(d.lines[1].words[1].start_ms, 3500);
}
#[test]
fn malformed_tags_are_literal_not_executed() {
    let d = parse("[00:01]<script>alert(1)</script>").unwrap();
    assert!(d.lines[0].text.contains("<script>"));
    assert!(d.lines[0].words.is_empty());
    let d = parse("[ti:Title]\nplain lyric\nsecond line").unwrap();
    assert_eq!(d.plain_text, "plain lyric\nsecond line");
}
#[test]
fn encodings_bom_utf16_gb18030() {
    let text = "[00:01.00]你好";
    assert_eq!(decode(text.as_bytes()).unwrap(), text);
    let mut b = vec![0xff, 0xfe];
    for u in text.encode_utf16() {
        b.extend(u.to_le_bytes());
    }
    assert_eq!(decode(&b).unwrap(), text);
    let (b, _, _) = encoding_rs::GB18030.encode(text);
    assert_eq!(decode(&b).unwrap(), text);
    assert!(decode(&[0xff, 0xfe, 0x00]).is_err());
    assert!(decode(b"a\0b").is_err());
}
#[test]
fn bounds_and_empty_input() {
    assert!(parse(&"x".repeat(MAX_BYTES + 1)).is_err());
    assert!(parse(&("[00:01]".repeat(20_001) + "x")).is_err());
    assert!(parse(&("[00:01]".repeat(1000) + &"x".repeat(5000))).is_err());
    assert!(parse("").unwrap().lines.is_empty());
}
#[test]
fn load_priority_and_embedded_id3_text() {
    use lofty::{ItemKey, Tag, TagExt, TagType};
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("song.wav");
    let imported = dir.path().join("import.lrc");
    let mut w = hound::WavWriter::create(
        &audio,
        hound::WavSpec {
            channels: 1,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..4410 {
        w.write_sample(0i16).unwrap();
    }
    w.finalize().unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    tag.insert_text(ItemKey::Lyrics, "[00:01.00]embedded".into());
    tag.save_to_path(&audio).unwrap();
    assert_eq!(load(&audio, &imported).source, "embedded");
    std::fs::write(audio.with_extension("lrc"), "[00:01]sidecar").unwrap();
    assert_eq!(load(&audio, &imported).lines[0].text, "sidecar");
    std::fs::write(&imported, "[00:01]imported").unwrap();
    assert_eq!(load(&audio, &imported).lines[0].text, "imported");
    std::fs::write(&imported, [0, 0]).unwrap();
    let d = load(&audio, &imported);
    assert_eq!(d.source, "sidecar");
    assert!(!d.warnings.is_empty());
}

#[test]
fn word_tags_cannot_expand_unboundedly_even_with_empty_text() {
    let text = "[00:01]".repeat(1000) + &"<00:01>".repeat(1000);
    assert!(parse(&text).is_err());
}
#[test]
fn blank_lines_are_timed_instrumental_breaks_and_metadata_is_not_lyric_text() {
    let d = parse("[ti:title]\n[ar:artist]\n[offset:-200]\n[00:02]\n[00:05]next").unwrap();
    assert_eq!(d.offset_ms, -200);
    assert_eq!(d.lines.len(), 2);
    assert_eq!(d.lines[0].text, "");
    assert_eq!(d.plain_text, "");
}

/// Minimal FLAC metadata fixture: tests the same Vorbis LYRICS tag used by real FLACs.
fn flac_with_lyrics(path: &std::path::Path, lyrics: &str) {
    flac_with_comments(path, &[format!("LYRICS={lyrics}")]);
}
fn flac_with_comments(path: &std::path::Path, tags: &[String]) {
    let mut data = b"fLaC".to_vec();
    data.extend([0, 0, 0, 34]); // non-last STREAMINFO
    let mut streaminfo = [0u8; 34];
    streaminfo[0..2].copy_from_slice(&4096u16.to_be_bytes());
    streaminfo[2..4].copy_from_slice(&4096u16.to_be_bytes());
    let packed = (44100u64 << 44) | (15u64 << 36) | 4410;
    streaminfo[10..18].copy_from_slice(&packed.to_be_bytes());
    data.extend(streaminfo);
    let mut comments = Vec::new();
    comments.extend(4u32.to_le_bytes());
    comments.extend(b"test");
    comments.extend((tags.len() as u32).to_le_bytes());
    for tag in tags {
        comments.extend((tag.len() as u32).to_le_bytes());
        comments.extend(tag.as_bytes());
    }
    data.push(0x84);
    data.extend(&(comments.len() as u32).to_be_bytes()[1..]);
    data.extend(comments);
    std::fs::write(path, data).unwrap();
}
#[test]
fn flac_embedded_plain_lyrics_render_as_full_text_without_fabricated_timing() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("embedded.flac");
    flac_with_lyrics(&audio, "first line\n第二行\nthird line");
    let d = load(&audio, &dir.path().join("not-imported.lrc"));
    assert_eq!(d.source, "embedded");
    assert!(d.lines.is_empty());
    assert_eq!(d.plain_text, "first line\n第二行\nthird line");
}
#[test]
fn flac_embedded_lrc_retains_sync_timestamps() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("timed.flac");
    flac_with_lyrics(&audio, "[00:01.20]first\n[00:02.50]第二行");
    let d = load(&audio, &dir.path().join("not-imported.lrc"));
    assert_eq!(d.source, "embedded");
    assert_eq!(d.lines.len(), 2);
    assert_eq!(d.lines[0].start_ms, 1200);
    assert_eq!(d.lines[1].start_ms, 2500);
}

#[test]
fn embedded_synchronized_tag_wins_over_untimed_lyrics_regardless_of_order() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("both.flac");
    for reverse in [false, true] {
        let mut tags = vec![
            "LYRICS=plain first line\nplain second line".to_string(),
            "SYNCEDLYRICS=[00:01.00]timed first\n[00:02.00]timed second".to_string(),
        ];
        if reverse {
            tags.reverse();
        }
        flac_with_comments(&audio, &tags);
        let d = load(&audio, &dir.path().join("missing.lrc"));
        assert_eq!(d.lines.len(), 2);
        assert_eq!(d.lines[0].start_ms, 1000);
        assert_eq!(d.source, "embedded");
        assert!(d.plain_text.is_empty());
    }
}
#[test]
fn explicit_plain_import_keeps_priority_over_embedded_timed_lyrics() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("song.flac");
    let imported = dir.path().join("manual.txt");
    flac_with_lyrics(&audio, "[00:01.00]embedded");
    std::fs::write(&imported, "my chosen text").unwrap();
    let d = load(&audio, &imported);
    assert_eq!(d.source, "imported");
    assert!(d.lines.is_empty());
    assert_eq!(d.plain_text, "my chosen text");
}
