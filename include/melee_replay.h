/*
 * melee_replay.h - C99 / C++17 ABI for melee-replay
 *
 * Clean, lean, zero-Apache-Arrow Super Smash Bros. Melee replay library
 * (.slp reader, streaming writer, console match codec, Gecko walker),
 * format-extensible for future Gelee and MEP-4 replay formats.
 *
 * Boolean flags use explicit `uint8_t` (0 = false, non-zero = true) rather
 * than C `bool` so hosts compiled with `-Dbool=int` (such as Melee decomp
 * ports) never mismatch ABI layout across C99/C17/C23/C++17/MSVC.
 *
 * SPDX-License-Identifier: MIT
 */

#ifndef MELEE_REPLAY_H
#define MELEE_REPLAY_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define MELEE_REPLAY_VERSION_MAJOR 0
#define MELEE_REPLAY_VERSION_MINOR 1
#define MELEE_REPLAY_VERSION_PATCH 0

#ifndef MELEE_REPLAY_API
#if defined(_WIN32) && !defined(MELEE_REPLAY_STATIC)
#if defined(MELEE_REPLAY_EXPORTS)
#define MELEE_REPLAY_API __declspec(dllexport)
#else
#define MELEE_REPLAY_API __declspec(dllimport)
#endif
#else
#define MELEE_REPLAY_API
#endif
#endif

/* First signed Slippi frame number (-123). */
#define MELEE_REPLAY_FIRST_FRAME (-123)

/* Byte length of the console `StartMeleeData` / Game Info block (0x138). */
#define MELEE_REPLAY_GAME_INFO_SIZE 312

/* Opaque handle to a parsed replay. */
typedef struct MeleeReplay MeleeReplay;

/* Opaque handle to a streaming Slippi `.slp` writer. */
typedef struct MeleeSlpWriter MeleeSlpWriter;

/* Replay format identifier (`MeleeReplayFormat`). */
typedef uint8_t MeleeReplayFormat;
enum {
    MELEE_REPLAY_FORMAT_UNKNOWN = 0,
    MELEE_REPLAY_FORMAT_SLP = 1
};

/* Return status codes (`int32_t`). */
enum {
    MELEE_REPLAY_OK = 0,
    MELEE_REPLAY_ERR_NULL = -1,
    MELEE_REPLAY_ERR_FORMAT = -2,
    MELEE_REPLAY_ERR_PARSE = -3,
    MELEE_REPLAY_ERR_IO = -4,
    MELEE_REPLAY_ERR_RANGE = -5,
    MELEE_REPLAY_ERR_STATE = -6,
    MELEE_REPLAY_ERR_PANIC = -99
};

/* High-level replay header summary. */
typedef struct MeleeReplayHeader {
    MeleeReplayFormat format;
    uint8_t version_major;
    uint8_t version_minor;
    uint8_t version_build;
    uint32_t start_seed;
    uint16_t stage_id;
    uint8_t is_pal;
    uint8_t is_frozen_ps;
    uint8_t minor_scene;
    uint8_t major_scene;
    uint8_t is_online;
    uint8_t is_teams;
    uint8_t has_game_end;
    uint8_t end_method;
    int8_t lras_initiator;
    uint8_t active_players;
    uint32_t frame_count;
    int32_t first_frame;
    int32_t last_frame;
} MeleeReplayHeader;

/* Per-port player configuration and display metadata (port 0..=3). */
typedef struct MeleeReplayPlayerInfo {
    uint8_t port;
    uint8_t slot_type;      /* 0=human, 1=cpu, 2=demo, 3=empty */
    uint8_t character_id;   /* external CSS character ID */
    uint8_t stocks;
    uint8_t costume;
    uint8_t team;
    uint8_t cpu_level;
    uint8_t is_active;
    char nametag[64];
    char display_name[128];
    char connect_code[32];
    char slippi_uid[64];
} MeleeReplayPlayerInfo;

/* Per-frame stage state (RNG seed, FoD platforms, Stadium transformation, Whispy). */
typedef struct MeleeReplayStageFrame {
    int32_t frame;
    uint8_t has_seed;
    uint32_t random_seed;
    uint8_t has_scene_frame;
    uint32_t scene_frame_counter;
    uint8_t has_fod_right;
    uint8_t has_fod_left;
    float fod_right;
    float fod_left;
    uint8_t has_stadium;
    uint16_t stadium_event;
    uint16_t stadium_type;
    uint8_t has_whispy;
    uint8_t whispy_direction;
} MeleeReplayStageFrame;

/* Pre-frame update snapshot (`0x37`). */
typedef struct MeleeReplayPreFrame {
    uint8_t present;
    uint8_t has_raw_x;
    uint8_t has_raw_y;
    uint8_t has_raw_c;
    uint8_t has_percent;
    int8_t raw_x;
    int8_t raw_y;
    int8_t raw_cx;
    int8_t raw_cy;
    uint16_t action_state;
    uint16_t physical_buttons;
    uint32_t processed_buttons;
    uint32_t random_seed;
    float x;
    float y;
    float facing;
    float joystick_x;
    float joystick_y;
    float cstick_x;
    float cstick_y;
    float trigger;
    float physical_l;
    float physical_r;
    float percent;
} MeleeReplayPreFrame;

/* Post-frame update snapshot (`0x38`). */
typedef struct MeleeReplayPostFrame {
    uint8_t present;
    uint8_t has_anim;
    uint8_t has_flags;
    uint8_t has_speeds;
    uint8_t has_hitlag;
    uint8_t internal_character_id;
    uint8_t stocks;
    uint8_t airborne;
    uint8_t jumps;
    uint8_t last_attack_landed;
    uint8_t combo_count;
    uint8_t last_hit_by;
    uint8_t l_cancel_status;
    uint8_t hurtbox_collision_state;
    uint16_t action_state;
    uint16_t last_ground_id;
    uint8_t state_bitflags[5];
    float x;
    float y;
    float facing;
    float percent;
    float shield_size;
    float action_state_frame;
    float misc_as;
    float air_vx;
    float vy;
    float kb_vx;
    float kb_vy;
    float ground_vx;
    float hitlag;
} MeleeReplayPostFrame;

/* ---- Format detection & parsing ------------------------------------------ */

/* Sniffs a replay buffer and returns its format (`MELEE_REPLAY_FORMAT_*`). */
MELEE_REPLAY_API MeleeReplayFormat melee_replay_detect_format(
    const uint8_t* data,
    size_t len);

/* Parses a replay from memory. Returns NULL on error. */
MELEE_REPLAY_API MeleeReplay* melee_replay_parse_bytes(
    const uint8_t* data,
    size_t len);

/* Parses a replay from a UTF-8 filesystem path. Returns NULL on error. */
MELEE_REPLAY_API MeleeReplay* melee_replay_parse_file(const char* path);

/* Frees a parsed replay handle (safe to call with NULL). */
MELEE_REPLAY_API void melee_replay_free(MeleeReplay* replay);

/* ---- Replay queries ------------------------------------------------------ */

/* Populates `out` with the replay's header summary. Returns `MELEE_REPLAY_OK` on success. */
MELEE_REPLAY_API int32_t melee_replay_get_header(
    const MeleeReplay* replay,
    MeleeReplayHeader* out);

/* Copies the raw `0x138`-byte console `StartMeleeData` block into `out_312`. */
MELEE_REPLAY_API int32_t melee_replay_get_raw_game_info(
    const MeleeReplay* replay,
    uint8_t out_312[MELEE_REPLAY_GAME_INFO_SIZE]);

/* Populates `out` for controller `port` (`0..=3`). */
MELEE_REPLAY_API int32_t melee_replay_get_player_info(
    const MeleeReplay* replay,
    uint8_t port,
    MeleeReplayPlayerInfo* out);

/* Returns the number of parsed frames (0 if `replay` is NULL). */
MELEE_REPLAY_API size_t melee_replay_frame_count(const MeleeReplay* replay);

/* Populates `out` with frame-level RNG/stage state at 0-based `frame_index`. */
MELEE_REPLAY_API int32_t melee_replay_get_stage_frame(
    const MeleeReplay* replay,
    size_t frame_index,
    MeleeReplayStageFrame* out);

/* Populates `out` with the pre-frame update at `(frame_index, port, is_follower)`. */
MELEE_REPLAY_API int32_t melee_replay_get_pre_frame(
    const MeleeReplay* replay,
    size_t frame_index,
    uint8_t port,
    uint8_t is_follower,
    MeleeReplayPreFrame* out);

/* Populates `out` with the post-frame update at `(frame_index, port, is_follower)`. */
MELEE_REPLAY_API int32_t melee_replay_get_post_frame(
    const MeleeReplay* replay,
    size_t frame_index,
    uint8_t port,
    uint8_t is_follower,
    MeleeReplayPostFrame* out);

/* Returns non-zero if the replay's Gecko codelist contains a 32-bit write to `address`. */
MELEE_REPLAY_API uint8_t melee_replay_gecko_has_write(
    const MeleeReplay* replay,
    uint32_t address);

/* Returns the byte length of the assembled Gecko codelist (0 if none or NULL). */
MELEE_REPLAY_API size_t melee_replay_gecko_len(const MeleeReplay* replay);

/* ---- Streaming `.slp` writer --------------------------------------------- */

/* Creates a streaming `.slp` writer at `path`. Returns NULL on error. */
MELEE_REPLAY_API MeleeSlpWriter* melee_slp_writer_create(const char* path);

/* Writes the `0x36` Game Start event using a `0x138`-byte console `StartMeleeData` block. */
MELEE_REPLAY_API int32_t melee_slp_writer_write_game_start(
    MeleeSlpWriter* writer,
    const uint8_t game_info_312[MELEE_REPLAY_GAME_INFO_SIZE],
    uint32_t random_seed,
    uint8_t is_pal,
    uint8_t is_frozen_ps,
    uint8_t minor_scene,
    uint8_t major_scene);

/* Writes a `0x3A` Frame Start event. */
MELEE_REPLAY_API int32_t melee_slp_writer_write_frame_start(
    MeleeSlpWriter* writer,
    int32_t frame,
    uint32_t random_seed,
    uint32_t scene_frame_counter);

/* Writes a `0x37` Pre-Frame Update event. */
MELEE_REPLAY_API int32_t melee_slp_writer_write_pre_frame(
    MeleeSlpWriter* writer,
    int32_t frame,
    uint8_t port,
    uint8_t is_follower,
    const MeleeReplayPreFrame* pre);

/* Writes a `0x38` Post-Frame Update event. */
MELEE_REPLAY_API int32_t melee_slp_writer_write_post_frame(
    MeleeSlpWriter* writer,
    int32_t frame,
    uint8_t port,
    uint8_t is_follower,
    const MeleeReplayPostFrame* post);

/* Writes a `0x3F` Fountain of Dreams platform height event (`is_left`: 0=right, 1=left). */
MELEE_REPLAY_API int32_t melee_slp_writer_write_fod(
    MeleeSlpWriter* writer,
    int32_t frame,
    uint8_t is_left,
    float height);

/* Writes a `0x41` Pokemon Stadium transformation event. */
MELEE_REPLAY_API int32_t melee_slp_writer_write_stadium(
    MeleeSlpWriter* writer,
    int32_t frame,
    uint16_t event_id,
    uint16_t transform_type);

/* Writes the `0x39` Game End event (`placements_4` may be NULL to default to -1). */
MELEE_REPLAY_API int32_t melee_slp_writer_write_game_end(
    MeleeSlpWriter* writer,
    uint8_t end_method,
    int8_t lras_initiator,
    const int8_t placements_4[4]);

/* Finalizes the `.slp` file (writes UBJSON metadata, backpatches raw length) and frees `writer`.
 * `played_on` and `start_at` are optional UTF-8 strings (may be NULL).
 * `writer` is always consumed and freed even if finalization returns an error. */
MELEE_REPLAY_API int32_t melee_slp_writer_finish(
    MeleeSlpWriter* writer,
    const char* played_on,
    const char* start_at);

/* Aborts and frees an unfinished `MeleeSlpWriter` (safe to call with NULL). */
MELEE_REPLAY_API void melee_slp_writer_free(MeleeSlpWriter* writer);

#ifdef __cplusplus
}
#endif

#endif /* MELEE_REPLAY_H */
