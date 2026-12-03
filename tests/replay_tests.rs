//! Synthetic integration tests for `melee-replay`.
//!
//! 100% clean-room BYOD: all fixtures are generated synthetically in memory.

use melee_replay::{
    DiffField, DiffOptions, Error, FIRST_FRAME, FodPlatforms, Frame, FrameStart, GAME_INFO_SIZE, GameEnd, GameInfo,
    GameStart, GeckoCode, GeckoCodeList, ParseOptions, PlayerInitData, PlayerMetadata, PlayerStartInfo, PostFrame,
    PostFrameVelocities, PreFrame, Replay, ReplayFormat, ReplayMetadata, SlippiVersion, SlpWriter,
    StadiumTransformation, compare_replays, detect_format, floats_equal, gecko_has_write, parse_replay,
    parse_replay_with_options, write_slp_to_vec,
};

fn build_sample_replay() -> Replay {
    let mut game_info = GameInfo {
        match_kind: 1,
        timer_enabled: true,
        friendly_fire: true,
        is_stock: true,
        disable_pausing: false,
        is_vs: true,
        is_teams: false,
        item_freq: -1,
        sd_penalty: -1,
        stage_id: 2, // Fountain of Dreams
        time_limit: 480,
        damage_ratio: 1.0,
        game_speed: 1.0,
        ..GameInfo::default()
    };
    game_info.players[0] = PlayerInitData {
        character_id: 2, // Fox
        slot_type: 0,    // Human
        stocks: 4,
        costume: 1,
        slot: 0,
        spawn_pos: 0,
        spawn_dir: 1,
        team: 0,
        rumble_enabled: true,
        ..PlayerInitData::default()
    };
    game_info.players[1] = PlayerInitData {
        character_id: 14, // Ice Climbers
        slot_type: 0,
        stocks: 4,
        costume: 2,
        slot: 1,
        spawn_pos: 1,
        spawn_dir: -1,
        team: 1,
        ..PlayerInitData::default()
    };

    let mut start = GameStart {
        version: SlippiVersion {
            major: 3,
            minor: 17,
            build: 0,
        },
        game_info: game_info.clone(),
        raw_game_info: game_info.to_bytes(),
        random_seed: 0xDEAD_BEEF,
        ucf_toggles: [[1, 1], [1, 1], [0, 0], [0, 0]],
        players: [
            PlayerStartInfo {
                nametag: "FOX".into(),
                display_name: "PlayerOne".into(),
                connect_code: "ONE#123".into(),
                slippi_uid: "uid-player-one-0001".into(),
            },
            PlayerStartInfo {
                nametag: "ICS".into(),
                display_name: "PlayerTwo".into(),
                connect_code: "TWO#456".into(),
                slippi_uid: "uid-player-two-0002".into(),
            },
            PlayerStartInfo::default(),
            PlayerStartInfo::default(),
        ],
        is_pal: false,
        is_frozen_ps: true,
        minor_scene: 2,
        major_scene: 8, // Slippi Online
        language: 1,
        match_id: "mode.unranked-2026-12-03T00:00:00.00-0".into(),
        game_number: 2,
        tiebreaker_number: 0,
    };
    start.sync_raw_game_info();

    // Build a Gecko codelist > 512 bytes so `0x10` Message Splitter spans 2 chunks.
    let mut gecko_codes = Vec::new();
    // 04 write to 0x80164B14 (Unlock Everything character check)
    gecko_codes.extend_from_slice(&0x0416_4B14u32.to_be_bytes());
    gecko_codes.extend_from_slice(&0x3860_0001u32.to_be_bytes());
    // 06 patch of 600 bytes to test multi-chunk reassembly
    gecko_codes.extend_from_slice(&0x0600_1234u32.to_be_bytes());
    gecko_codes.extend_from_slice(&600u32.to_be_bytes());
    gecko_codes.extend(std::iter::repeat_n(0xAAu8, 600));
    // C2 ASM insert (1 line = 8 bytes)
    gecko_codes.extend_from_slice(&0xC200_5678u32.to_be_bytes());
    gecko_codes.extend_from_slice(&1u32.to_be_bytes());
    gecko_codes.extend_from_slice(&[0x60, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    // F0 end sentinel
    gecko_codes.extend_from_slice(&[0xF0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);

    let mut f0 = Frame::empty(FIRST_FRAME);
    f0.start = Some(FrameStart {
        random_seed: 0x1111_2222,
        scene_frame_counter: Some(10),
    });
    f0.pre[0][0] = Some(PreFrame {
        random_seed: 0x1111_2222,
        action_state: 14,
        x: -40.0,
        y: 0.0,
        facing: 1.0,
        joystick_x: 0.9875,
        joystick_y: -0.25,
        cstick_x: 0.5,
        cstick_y: -0.5,
        trigger: 0.25,
        processed_buttons: 0x0000_0100,
        physical_buttons: 0x0100,
        physical_l: 0.25,
        physical_r: 0.0,
        raw_analog_x: Some(79),
        percent: Some(0.0),
        raw_analog_y: Some(-20),
        raw_cstick_x: Some(40),
        raw_cstick_y: Some(-40),
    });
    f0.post[0][0] = Some(PostFrame {
        internal_character_id: 1, // Fox
        action_state: 14,
        x: -39.5,
        y: 0.25,
        facing: 1.0,
        percent: 12.5,
        shield_size: 60.0,
        last_attack_landed: 0,
        combo_count: 0,
        last_hit_by: 6,
        stocks_remaining: 4,
        action_state_frame: Some(1.0),
        state_bitflags: Some([0x10, 0x04, 0x80, 0x02, 0x00]),
        misc_as: Some(5.0),
        is_airborne: Some(false),
        last_ground_id: Some(7),
        jumps_remaining: Some(2),
        l_cancel_status: Some(1),
        hurtbox_collision_state: Some(0),
        velocities: Some(PostFrameVelocities {
            air_x: 0.5,
            y: 0.0,
            knockback_x: 0.0,
            knockback_y: 0.0,
            ground_x: 1.25,
        }),
        hitlag_remaining: Some(3.0),
        animation_index: Some(42),
        instance_hit_by: Some(1),
        instance_id: Some(2),
    });
    // Port 1 follower (Nana)
    f0.post[1][1] = Some(PostFrame {
        internal_character_id: 11,
        action_state: 14,
        x: 42.0,
        y: 0.0,
        facing: -1.0,
        percent: 0.0,
        shield_size: 60.0,
        stocks_remaining: 4,
        action_state_frame: Some(0.0),
        state_bitflags: Some([0; 5]),
        misc_as: Some(0.0),
        is_airborne: Some(false),
        last_ground_id: Some(0),
        jumps_remaining: Some(2),
        l_cancel_status: Some(0),
        hurtbox_collision_state: Some(0),
        velocities: Some(PostFrameVelocities::default()),
        hitlag_remaining: Some(0.0),
        animation_index: Some(0),
        instance_hit_by: Some(0),
        instance_id: Some(0),
        ..PostFrame::default()
    });
    f0.fod = FodPlatforms {
        right: Some(15.25),
        left: Some(22.75),
    };
    f0.stadium = Some(StadiumTransformation {
        event: 1,
        transformation_type: 6,
    });
    f0.whispy_direction = Some(2);
    f0.latest_finalized_frame = Some(FIRST_FRAME);

    // Second frame without explicit FoD/Stadium events to test carry-forward.
    let mut f1 = Frame::empty(FIRST_FRAME + 1);
    f1.start = Some(FrameStart {
        random_seed: 0x3333_4444,
        scene_frame_counter: Some(11),
    });
    f1.post[0][0] = f0.post[0][0];
    if let Some(p) = f1.post[0][0].as_mut() {
        p.x = -38.25;
        p.action_state_frame = Some(2.0);
    }

    let end = GameEnd {
        end_method: 2,
        lras_initiator: Some(-1),
        placements: Some([0, 1, -1, -1]),
    };

    let metadata = ReplayMetadata {
        start_at: Some("2026-12-03T21:00:00Z".into()),
        last_frame: Some(FIRST_FRAME + 1),
        played_on: Some("tgg-melee".into()),
        console_nick: Some("dev-box".into()),
        players: [
            Some(PlayerMetadata {
                characters: vec![(1, 2)],
                netplay_name: Some("PlayerOne".into()),
                connect_code: Some("ONE#123".into()),
            }),
            None,
            None,
            None,
        ],
    };

    Replay {
        format: ReplayFormat::Slp,
        start,
        frames: vec![f0, f1],
        end: Some(end),
        gecko_codes,
        metadata: Some(metadata),
    }
}

#[test]
fn full_slp_write_read_roundtrip() {
    let original = build_sample_replay();
    let bytes = write_slp_to_vec(&original).expect("serialize .slp");

    assert_eq!(detect_format(&bytes), Some(ReplayFormat::Slp));

    let parsed = parse_replay(&bytes).expect("parse written .slp");
    assert_eq!(parsed.format, ReplayFormat::Slp);
    assert_eq!(parsed.start.version, original.start.version);
    assert_eq!(parsed.start.raw_game_info, original.start.raw_game_info);
    assert_eq!(parsed.start.game_info, original.start.game_info);
    assert_eq!(parsed.start.random_seed, 0xDEAD_BEEF);
    assert!(parsed.start.is_online());
    assert!(parsed.start.is_frozen_ps);
    assert_eq!(parsed.start.players[0].nametag, "FOX");
    assert_eq!(parsed.start.players[0].display_name, "PlayerOne");
    assert_eq!(parsed.start.players[0].connect_code, "ONE#123");
    assert_eq!(parsed.start.players[0].slippi_uid, "uid-player-one-0001");
    assert_eq!(parsed.start.match_id, original.start.match_id);
    assert_eq!(parsed.start.game_number, 2);

    // Gecko reassembly across 2 chunks
    assert_eq!(parsed.gecko_codes, original.gecko_codes);
    assert!(parsed.gecko_has_write(0x8016_4B14));
    assert!(!parsed.gecko_has_write(0x8015_D968));

    // Frames & stage carry-forward
    assert_eq!(parsed.frame_count(), 2);
    let pf0 = parsed.frame(FIRST_FRAME).expect("frame -123");
    assert_eq!(pf0.pre[0][0], original.frames[0].pre[0][0]);
    assert_eq!(pf0.post[0][0], original.frames[0].post[0][0]);
    assert_eq!(pf0.post[1][1], original.frames[0].post[1][1]);
    assert_eq!(pf0.fod.right, Some(15.25));
    assert_eq!(pf0.fod.left, Some(22.75));
    assert_eq!(pf0.whispy_direction, Some(2));
    assert_eq!(pf0.latest_finalized_frame, Some(FIRST_FRAME));

    let pf1 = parsed.frame(FIRST_FRAME + 1).expect("frame -122");
    assert_eq!(pf1.fod.right, Some(15.25));
    assert_eq!(pf1.fod.left, Some(22.75));
    assert_eq!(
        pf1.stadium,
        Some(StadiumTransformation {
            event: 1,
            transformation_type: 6,
        })
    );

    assert_eq!(parsed.end, original.end);
    let meta = parsed.metadata.as_ref().expect("metadata parsed");
    assert_eq!(meta.start_at.as_deref(), Some("2026-12-03T21:00:00Z"));
    assert_eq!(meta.played_on.as_deref(), Some("tgg-melee"));
    assert_eq!(meta.console_nick.as_deref(), Some("dev-box"));
    assert_eq!(meta.last_frame, Some(FIRST_FRAME + 1));
    assert_eq!(meta.players[0].as_ref().expect("p0 meta").characters, vec![(1, 2)]);

    // Deterministic differ confirms exact match.
    let report = compare_replays(&parsed, &parsed, &DiffOptions::default());
    assert!(report.is_match());
    assert_eq!(report.frames_compared, 2);
    assert_eq!(report.frames_differing, 0);
}

#[test]
fn streaming_writer_file_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("streamed.slp");
    let original = build_sample_replay();

    let mut w = SlpWriter::create(&path).expect("create writer");
    w.write_game_start(&original.start).expect("start");
    w.write_gecko_codes(&original.gecko_codes).expect("gecko");
    for f in &original.frames {
        w.write_frame(f).expect("frame");
    }
    w.write_game_end(&original.end.expect("end")).expect("game end");
    w.finish(original.metadata.as_ref()).expect("finish");

    let parsed = melee_replay::parse_replay_file(&path).expect("parse file");
    assert_eq!(parsed.frame_count(), 2);
    assert_eq!(parsed.start.game_info.stage_id, 2);
    assert!(parsed.gecko_has_write(0x8016_4B14));
}

#[test]
fn game_info_0x138_bidirectional_roundtrip() {
    let mut raw = [0u8; GAME_INFO_SIZE];
    // Populate every rule byte + non-zero console callbacks (0x38..0x60) to verify zeroing on encode.
    raw[0x00] = 0b0011_0011;
    raw[0x01] = 0b1010_1011;
    raw[0x02] = 0b1011_1110;
    raw[0x03] = 0x5A;
    raw[0x04] = 0b1100_1011;
    raw[0x05] = 0xA5;
    raw[0x06] = 0x11;
    raw[0x07] = 0x22;
    raw[0x08] = 1; // is_teams
    raw[0x09] = 0x33;
    raw[0x0A] = 0x44;
    raw[0x0B] = (-1i8) as u8;
    raw[0x0C] = (-2i8) as u8;
    raw[0x0D] = 110;
    raw[0x0E..0x10].copy_from_slice(&31u16.to_be_bytes());
    raw[0x10..0x14].copy_from_slice(&480u32.to_be_bytes());
    raw[0x14] = 7;
    raw[0x18..0x1C].copy_from_slice(&0x0102_0304u32.to_be_bytes());
    raw[0x1C..0x20].copy_from_slice(&0x0506_0708u32.to_be_bytes());
    raw[0x20..0x28].copy_from_slice(&0x1122_3344_5566_7788u64.to_be_bytes());
    raw[0x28..0x2C].copy_from_slice(&0x0000_0009u32.to_be_bytes());
    raw[0x2C..0x30].copy_from_slice(&1.25f32.to_bits().to_be_bytes());
    raw[0x30..0x34].copy_from_slice(&1.5f32.to_bits().to_be_bytes());
    raw[0x34..0x38].copy_from_slice(&2.0f32.to_bits().to_be_bytes());
    raw[0x38..0x60].fill(0xCC); // console function pointers must be cleared on encode

    for slot in 0..6 {
        let p = &mut raw[0x60 + slot * 0x24..][..0x24];
        p[0x00] = (slot + 1) as u8;
        p[0x01] = if slot < 4 { 0 } else { 3 };
        p[0x02] = 4;
        p[0x03] = slot as u8;
        p[0x04] = slot as u8;
        p[0x05] = (-1i8) as u8;
        p[0x06] = 1;
        p[0x07] = 2;
        p[0x08] = 9;
        p[0x09] = (slot % 3) as u8;
        p[0x0A] = 0x78;
        p[0x0B] = 0x05;
        p[0x0C] = 0b1010_1101;
        p[0x0D] = 0x3C;
        p[0x0E] = 4;
        p[0x0F] = 9;
        p[0x10..0x12].copy_from_slice(&25u16.to_be_bytes());
        p[0x12..0x14].copy_from_slice(&30u16.to_be_bytes());
        p[0x14..0x16].copy_from_slice(&150u16.to_be_bytes());
        p[0x18..0x1C].copy_from_slice(&1.1f32.to_bits().to_be_bytes());
        p[0x1C..0x20].copy_from_slice(&0.9f32.to_bits().to_be_bytes());
        p[0x20..0x24].copy_from_slice(&1.05f32.to_bits().to_be_bytes());
    }

    let decoded = GameInfo::decode(&raw);
    assert_eq!(decoded.match_kind, 1);
    assert_eq!(decoded.x0_3, 4);
    assert!(decoded.timer_enabled);
    assert!(decoded.timer_counts_up);
    assert!(decoded.timer_shows_hours);
    assert!(decoded.friendly_fire);
    assert!(decoded.is_stock);
    assert!(decoded.single_button);
    assert!(decoded.disable_pausing);
    assert!(decoded.is_vs);
    assert!(decoded.is_teams);
    assert_eq!(decoded.item_freq, -1);
    assert_eq!(decoded.sd_penalty, -2);
    assert_eq!(decoded.stage_id, 31);
    assert_eq!(decoded.time_limit, 480);
    assert_eq!(decoded.damage_ratio, 1.5);
    assert_eq!(decoded.game_speed, 2.0);
    assert_eq!(decoded.active_port_count(), 4);
    assert!(decoded.players[0].rumble_enabled);
    assert!(decoded.players[0].vs_metal);
    assert!(decoded.players[0].vs_invisible);

    let reencoded = decoded.to_bytes();
    assert!(reencoded[0x38..0x60].iter().all(|&b| b == 0));

    // Everything outside `0x38..0x60` (and padding bytes `0x15..0x18` / player `0x16..0x18`) matches identically.
    let mut expected = raw;
    expected[0x38..0x60].fill(0);
    assert_eq!(reencoded, expected);

    // Invalid slice length is rejected cleanly.
    assert!(matches!(
        GameInfo::decode_slice(&[0u8; 10]),
        Err(Error::InvalidGameInfoLength { actual: 10 })
    ));
}

fn wrap_raw_slp(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"{U\x03raw[$U#l");
    out.extend_from_slice(&(raw.len() as u32).to_be_bytes());
    out.extend_from_slice(raw);
    out.push(b'}');
    out
}

#[test]
fn malformed_slp_guards_prevent_underflow_oob_and_oom() {
    // 1. table_len == 0 underflow guard (audited C bug)
    let raw_zero_table = [0x35u8, 0x00];
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_zero_table)),
        Err(Error::InvalidEventTable(_))
    ));

    // 2. table_len exceeds raw length
    let raw_oob_table = [0x35u8, 0x40, 0x36, 0x01, 0x00];
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_oob_table)),
        Err(Error::InvalidEventTable(_))
    ));

    // 3. Truncated 0x36 Game Start declared with too-small payload in 0x35 table
    let mut raw_short_start = vec![0x35, 4, 0x36, 0x00, 0x10];
    raw_short_start.push(0x36);
    raw_short_start.extend_from_slice(&[0u8; 0x10]);
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_short_start)),
        Err(Error::TruncatedEvent { command: 0x36, .. })
    ));

    // 4. Truncated 0x37 Pre-Frame
    let mut raw_short_pre = vec![0x35, 7, 0x36, 0x01, 0x40, 0x37, 0x00, 0x08];
    raw_short_pre.push(0x36);
    raw_short_pre.extend_from_slice(&[0u8; 0x140]);
    raw_short_pre.push(0x37);
    raw_short_pre.extend_from_slice(&[0u8; 8]);
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_short_pre)),
        Err(Error::TruncatedEvent { command: 0x37, .. })
    ));

    // 5. Truncated 0x38 Post-Frame
    let mut raw_short_post = vec![0x35, 7, 0x36, 0x01, 0x40, 0x38, 0x00, 0x0A];
    raw_short_post.push(0x36);
    raw_short_post.extend_from_slice(&[0u8; 0x140]);
    raw_short_post.push(0x38);
    raw_short_post.extend_from_slice(&[0u8; 0x0A]);
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_short_post)),
        Err(Error::TruncatedEvent { command: 0x38, .. })
    ));

    // 6. 0x10 Message Splitter with part = 0xFFFF (> 0x200)
    let mut raw_bad_split = vec![0x35, 7, 0x36, 0x01, 0x40, 0x10, 0x02, 0x04];
    raw_bad_split.push(0x36);
    raw_bad_split.extend_from_slice(&[0u8; 0x140]);
    let mut split = [0u8; 0x205];
    split[0] = 0x10;
    split[0x201..0x203].copy_from_slice(&0xFFFFu16.to_be_bytes());
    split[0x203] = 0x3D;
    raw_bad_split.extend_from_slice(&split);
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_bad_split)),
        Err(Error::InvalidSplitMessage {
            part_size: 0xFFFF,
            max_part_size: 0x200
        })
    ));

    // 7. Gecko total buffer cap
    let mut raw_huge_gecko = vec![0x35, 7, 0x36, 0x01, 0x40, 0x10, 0x02, 0x04];
    raw_huge_gecko.push(0x36);
    raw_huge_gecko.extend_from_slice(&[0u8; 0x140]);
    let mut chunk = [0u8; 0x205];
    chunk[0] = 0x10;
    chunk[0x201..0x203].copy_from_slice(&512u16.to_be_bytes());
    chunk[0x203] = 0x3D;
    raw_huge_gecko.extend_from_slice(&chunk);
    raw_huge_gecko.extend_from_slice(&chunk);
    let opts = ParseOptions {
        max_gecko_bytes: 600,
        ..ParseOptions::default()
    };
    assert!(matches!(
        parse_replay_with_options(&wrap_raw_slp(&raw_huge_gecko), &opts),
        Err(Error::GeckoBufferExceeded { size: 1024, limit: 600 })
    ));

    // 8. Huge frame number `frame = i32::MAX` (OOM DoS guard)
    let mut raw_oom_frame = vec![0x35, 7, 0x36, 0x01, 0x40, 0x3A, 0x00, 0x08];
    raw_oom_frame.push(0x36);
    raw_oom_frame.extend_from_slice(&[0u8; 0x140]);
    raw_oom_frame.push(0x3A);
    raw_oom_frame.extend_from_slice(&i32::MAX.to_be_bytes());
    raw_oom_frame.extend_from_slice(&0u32.to_be_bytes());
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_oom_frame)),
        Err(Error::FrameOutOfRange { frame: i32::MAX, .. })
    ));

    // 9. Frame below FIRST_FRAME (-124 and i32::MIN)
    let mut raw_neg_frame = vec![0x35, 7, 0x36, 0x01, 0x40, 0x3A, 0x00, 0x08];
    raw_neg_frame.push(0x36);
    raw_neg_frame.extend_from_slice(&[0u8; 0x140]);
    raw_neg_frame.push(0x3A);
    raw_neg_frame.extend_from_slice(&i32::MIN.to_be_bytes());
    raw_neg_frame.extend_from_slice(&0u32.to_be_bytes());
    assert!(matches!(
        parse_replay(&wrap_raw_slp(&raw_neg_frame)),
        Err(Error::FrameOutOfRange { frame: i32::MIN, .. })
    ));

    // 10. Unsupported format
    assert_eq!(detect_format(b"hello world"), None);
    assert!(matches!(parse_replay(b"hello world"), Err(Error::UnsupportedFormat)));
}

#[test]
fn gecko_walker_prevents_u32_wraparound_and_mul_overflow() {
    // `06` with bytes = 0xFFFF_FFFD: `(bytes + 7) & !7` would wrap to 0 in u32 C code (infinite loop)!
    let mut bad_06 = Vec::new();
    bad_06.extend_from_slice(&0x0600_1000u32.to_be_bytes());
    bad_06.extend_from_slice(&0xFFFF_FFFDu32.to_be_bytes());
    bad_06.extend_from_slice(&0x0416_4B14u32.to_be_bytes());
    bad_06.extend_from_slice(&0x3860_0001u32.to_be_bytes());

    let codes: Vec<_> = GeckoCodeList::new(&bad_06).iter().collect();
    assert_eq!(codes, vec![GeckoCode::Stopped { kind: 0x06, offset: 0 }]);
    assert!(!gecko_has_write(&bad_06, 0x8016_4B14));

    // `C2` with lines = 0xFFFF_FFFF: `lines * 8` must not overflow!
    let mut bad_c2 = Vec::new();
    bad_c2.extend_from_slice(&0xC200_2000u32.to_be_bytes());
    bad_c2.extend_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
    let c2_codes: Vec<_> = GeckoCodeList::new(&bad_c2).iter().collect();
    assert_eq!(c2_codes, vec![GeckoCode::Stopped { kind: 0xC2, offset: 0 }]);

    // Valid mixed codelist: 00, 02, 04, 06 (padded to 8), C2, F0
    let mut valid = Vec::new();
    valid.extend_from_slice(&0x0000_0100u32.to_be_bytes());
    valid.extend_from_slice(&0x0000_0042u32.to_be_bytes());
    valid.extend_from_slice(&0x0200_0200u32.to_be_bytes());
    valid.extend_from_slice(&0x0001_BEEFu32.to_be_bytes());
    valid.extend_from_slice(&0x0600_0300u32.to_be_bytes());
    valid.extend_from_slice(&3u32.to_be_bytes());
    valid.extend_from_slice(&[1, 2, 3, 0, 0, 0, 0, 0]);
    valid.extend_from_slice(&0x0416_4B14u32.to_be_bytes());
    valid.extend_from_slice(&0x3860_0001u32.to_be_bytes());
    valid.extend_from_slice(&[0xF0, 0, 0, 0, 0, 0, 0, 0]);

    assert!(gecko_has_write(&valid, 0x8016_4B14));
    let parsed: Vec<_> = GeckoCodeList::new(&valid).iter().collect();
    assert_eq!(parsed.len(), 5);
    assert_eq!(
        parsed[2],
        GeckoCode::PatchBytes {
            address: 0x8000_0300,
            data: &[1, 2, 3]
        }
    );
    assert_eq!(parsed[4], GeckoCode::End);
}

#[test]
fn deterministic_differ_catches_single_bit_float_divergence() {
    let expected = build_sample_replay();
    let mut actual = expected.clone();

    // Flip a single LSB in frame -122's X position (1 ULP difference).
    let p = actual.frames[1].post[0][0].as_mut().expect("p0 post");
    let orig_x = p.x;
    p.x = f32::from_bits(orig_x.to_bits() + 1);

    let strict = DiffOptions::default();
    let report = compare_replays(&expected, &actual, &strict);
    assert!(!report.is_match());
    assert_eq!(report.frames_differing, 1);
    assert_eq!(report.first_divergent_frame, Some(FIRST_FRAME + 1));
    assert_eq!(report.diffs.len(), 1);
    assert_eq!(report.diffs[0].fields.len(), 1);
    assert_eq!(report.diffs[0].fields[0].field, DiffField::PositionX);
    assert_eq!(report.diffs[0].fields[0].port, Some(0));

    // With epsilon tolerance, the 1-ULP difference is accepted.
    let tolerant = DiffOptions {
        float_tolerance: Some(1e-4),
        ..DiffOptions::default()
    };
    assert!(compare_replays(&expected, &actual, &tolerant).is_match());

    // NaN and signed-zero semantics
    assert!(floats_equal(f32::NAN, f32::NAN, &strict));
    assert!(!floats_equal(
        f32::NAN,
        f32::NAN,
        &DiffOptions {
            nan_equal: false,
            ..strict
        }
    ));
    assert!(!floats_equal(0.0, -0.0, &strict));
    assert!(floats_equal(
        0.0,
        -0.0,
        &DiffOptions {
            signed_zero_equal: true,
            ..strict
        }
    ));
}

#[test]
fn unfinalized_live_slp_with_zero_raw_len_parses_cleanly() {
    let original = build_sample_replay();
    let mut bytes = write_slp_to_vec(&original).expect("write");
    // Zero out the 4-byte UBJSON raw length to simulate a live/unfinalized recording.
    bytes[11..15].copy_from_slice(&0u32.to_be_bytes());
    let parsed = parse_replay(&bytes).expect("parse live .slp");
    assert_eq!(parsed.frame_count(), 2);
    assert_eq!(parsed.start.game_info.stage_id, 2);
}

#[cfg(feature = "serde")]
#[test]
fn serde_json_roundtrip() {
    let original = build_sample_replay();
    let json = serde_json::to_string(&original).expect("serialize replay JSON");
    let decoded: Replay = serde_json::from_str(&json).expect("deserialize replay JSON");
    assert_eq!(decoded, original);
}

#[cfg(feature = "c-api")]
#[test]
fn c_header_contains_expected_version() {
    assert!(melee_replay::C_HEADER.contains("#define MELEE_REPLAY_VERSION_MAJOR 0"));
    assert!(melee_replay::C_HEADER.contains("#define MELEE_REPLAY_VERSION_MINOR 1"));
    assert!(melee_replay::C_HEADER.contains("#define MELEE_REPLAY_VERSION_PATCH 0"));
    assert!(!melee_replay::C_HEADER.contains("stdbool.h"));
}
