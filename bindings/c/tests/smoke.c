/* Smoke test for melee_replay.h (C99 with -Dbool=int + C++17). */
#define _CRT_SECURE_NO_WARNINGS
#include "melee_replay.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(void) {
    const char* tmp = getenv("TMPDIR");
#ifdef _WIN32
    if (tmp == NULL) {
        tmp = getenv("TEMP");
    }
#endif
    if (tmp == NULL) {
        tmp = "/tmp";
    }
    char path[512];
    snprintf(path, sizeof path, "%s/melee-replay-c-smoke.slp", tmp);

    /* Build a minimal 0x138 console GameInfo block: stage 31 (Battlefield), P1 Fox human, P2 Marth human. */
    uint8_t game_info[MELEE_REPLAY_GAME_INFO_SIZE];
    memset(game_info, 0, sizeof game_info);
    game_info[0x0E] = 0x00;
    game_info[0x0F] = 31; /* stage_id = 31 (Battlefield) */
    for (int i = 0; i < 6; i++) {
        game_info[0x60 + i * 0x24 + 0x01] = 3; /* empty */
    }
    /* Port 0: Fox (2), Human (0), 4 stocks */
    game_info[0x60 + 0x00] = 2;
    game_info[0x60 + 0x01] = 0;
    game_info[0x60 + 0x02] = 4;
    /* Port 1: Marth (9), Human (0), 4 stocks */
    game_info[0x60 + 0x24 + 0x00] = 9;
    game_info[0x60 + 0x24 + 0x01] = 0;
    game_info[0x60 + 0x24 + 0x02] = 4;

    MeleeSlpWriter* w = melee_slp_writer_create(path);
    assert(w != NULL);
    assert(melee_slp_writer_write_game_start(w, game_info, 0x12345678u, 0, 1, 2, 8) == MELEE_REPLAY_OK);
    assert(melee_slp_writer_write_frame_start(w, MELEE_REPLAY_FIRST_FRAME, 0x12345678u, 1u) == MELEE_REPLAY_OK);

    MeleeReplayPreFrame pre;
    memset(&pre, 0, sizeof pre);
    pre.present = 1;
    pre.has_raw_x = 1;
    pre.has_raw_y = 1;
    pre.has_raw_c = 1;
    pre.has_percent = 1;
    pre.raw_x = 80;
    pre.raw_y = -40;
    pre.raw_cx = 10;
    pre.raw_cy = -10;
    pre.action_state = 14;
    pre.joystick_x = 1.0f;
    pre.joystick_y = -0.5f;
    pre.x = -20.5f;
    pre.y = 10.25f;
    pre.facing = 1.0f;
    pre.percent = 12.5f;
    assert(melee_slp_writer_write_pre_frame(w, MELEE_REPLAY_FIRST_FRAME, 0, 0, &pre) == MELEE_REPLAY_OK);

    MeleeReplayPostFrame post;
    memset(&post, 0, sizeof post);
    post.present = 1;
    post.has_anim = 1;
    post.has_flags = 1;
    post.has_speeds = 1;
    post.has_hitlag = 1;
    post.internal_character_id = 1; /* Fox internal */
    post.stocks = 4;
    post.airborne = 1;
    post.jumps = 1;
    post.action_state = 14;
    post.x = -19.25f;
    post.y = 11.0f;
    post.facing = 1.0f;
    post.percent = 12.5f;
    post.shield_size = 60.0f;
    post.action_state_frame = 3.0f;
    post.air_vx = 1.5f;
    post.vy = -0.75f;
    post.hitlag = 2.0f;
    assert(melee_slp_writer_write_post_frame(w, MELEE_REPLAY_FIRST_FRAME, 0, 0, &post) == MELEE_REPLAY_OK);
    assert(melee_slp_writer_write_fod(w, MELEE_REPLAY_FIRST_FRAME, 0, 20.0f) == MELEE_REPLAY_OK);
    assert(melee_slp_writer_write_stadium(w, MELEE_REPLAY_FIRST_FRAME, 2, 6) == MELEE_REPLAY_OK);

    int8_t placements[4] = {0, 1, -1, -1};
    assert(melee_slp_writer_write_game_end(w, 2, -1, placements) == MELEE_REPLAY_OK);
    assert(melee_slp_writer_finish(w, "tgg-melee", "2026-12-03T00:00:00Z") == MELEE_REPLAY_OK);

    /* Read back and verify via file API + format detection. */
    MeleeReplay* r = melee_replay_parse_file(path);
    assert(r != NULL);
    assert(melee_replay_frame_count(r) == 1);
    assert(melee_replay_gecko_len(r) == 0);
    assert(melee_replay_gecko_has_write(r, 0x80164B14u) == 0);

    MeleeReplayHeader hdr;
    memset(&hdr, 0, sizeof hdr);
    assert(melee_replay_get_header(r, &hdr) == MELEE_REPLAY_OK);
    assert(hdr.format == MELEE_REPLAY_FORMAT_SLP);
    assert(hdr.stage_id == 31);
    assert(hdr.start_seed == 0x12345678u);
    assert(hdr.is_frozen_ps == 1);
    assert(hdr.is_online == 1);
    assert(hdr.active_players == 2);
    assert(hdr.has_game_end == 1);
    assert(hdr.end_method == 2);
    assert(hdr.first_frame == MELEE_REPLAY_FIRST_FRAME);
    assert(hdr.last_frame == MELEE_REPLAY_FIRST_FRAME);

    uint8_t raw_info[MELEE_REPLAY_GAME_INFO_SIZE];
    assert(melee_replay_get_raw_game_info(r, raw_info) == MELEE_REPLAY_OK);
    assert(memcmp(raw_info, game_info, sizeof game_info) == 0);

    MeleeReplayPlayerInfo p0;
    assert(melee_replay_get_player_info(r, 0, &p0) == MELEE_REPLAY_OK);
    assert(p0.character_id == 2);
    assert(p0.is_active == 1);

    MeleeReplayStageFrame sf;
    assert(melee_replay_get_stage_frame(r, 0, &sf) == MELEE_REPLAY_OK);
    assert(sf.frame == MELEE_REPLAY_FIRST_FRAME);
    assert(sf.has_seed == 1);
    assert(sf.random_seed == 0x12345678u);
    assert(sf.has_fod_right == 1);
    assert(sf.fod_right == 20.0f);
    assert(sf.has_stadium == 1);
    assert(sf.stadium_event == 2);
    assert(sf.stadium_type == 6);

    MeleeReplayPreFrame got_pre;
    assert(melee_replay_get_pre_frame(r, 0, 0, 0, &got_pre) == MELEE_REPLAY_OK);
    assert(got_pre.present == 1);
    assert(got_pre.raw_x == 80);
    assert(got_pre.raw_y == -40);
    assert(got_pre.raw_cx == 10);
    assert(got_pre.raw_cy == -10);
    assert(got_pre.x == -20.5f);

    MeleeReplayPostFrame got_post;
    assert(melee_replay_get_post_frame(r, 0, 0, 0, &got_post) == MELEE_REPLAY_OK);
    assert(got_post.present == 1);
    assert(got_post.internal_character_id == 1);
    assert(got_post.stocks == 4);
    assert(got_post.airborne == 1);
    assert(got_post.air_vx == 1.5f);
    assert(got_post.hitlag == 2.0f);

    /* Confirm format sniffing works on raw bytes too. */
    FILE* f = fopen(path, "rb");
    assert(f != NULL);
    uint8_t head[32];
    size_t n = fread(head, 1, sizeof head, f);
    fclose(f);
    assert(n >= 16);
    assert(melee_replay_detect_format(head, n) == MELEE_REPLAY_FORMAT_SLP);
    assert(melee_replay_detect_format((const uint8_t*)"not-a-replay", 12) == MELEE_REPLAY_FORMAT_UNKNOWN);

    melee_replay_free(r);
    remove(path);

    printf("melee_replay C99 smoke OK\n");
    return 0;
}
