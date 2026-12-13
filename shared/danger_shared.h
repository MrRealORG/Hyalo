/*
 * danger_shared.h - the binary contract between DangerOS.exe (Rust) and danger_glass.dll (C++).
 *
 * The user-facing config lives in %APPDATA%\DangerOS\config.toml and is parsed ONLY by the daemon.
 * The daemon publishes the parsed values into a small named shared-memory block so the DLL inside
 * explorer.exe never has to parse files. Mirror: daemon/src/shared.rs (keep both in sync).
 *
 * Signalling (all names live in the per-session "Local\" namespace):
 *   Local\DangerOSConfig_v1        file mapping, DANGER_MAP_SIZE bytes, holds DangerOSSharedConfig
 *   Local\DangerOSReload_<pid>     auto-reset event created by the DLL inside explorer <pid>.
 *                               Its existence also means "the DLL is loaded in <pid>".
 *   Local\DangerOSLoaded_<pid>     manual-reset event created by the daemon before injecting;
 *                               the DLL sets it once initialised.
 *   Local\DangerOSEngine6_<pid>    created by a v0.6+ DLL (never signalled); DangerOS.exe v0.6 asks for an
 *                               Explorer restart while an older engine is loaded.
 *   Local\DangerOSEngine4_<pid>    created by a v0.4+ DLL (never signalled). If the reload event exists
 *                               but this one does not, Explorer still runs an older engine.
 *
 * Write protocol (seqlock): daemon sets generation to an odd value, writes the fields, then sets
 * generation to the next even value. Readers retry if generation is odd or changed while copying.
 */
#ifndef DANGER_SHARED_H
#define DANGER_SHARED_H

#include <stdint.h>

#define DANGER_MAGIC 0x4F4C4148u /* 'HALO' little-endian */
#define DANGER_ABI_VERSION 1u
#define DANGER_MAP_SIZE 4096u

#define DANGER_MAP_NAME L"Local\\DangerOSConfig_v1"
#define DANGER_RELOAD_EVENT_FMT L"Local\\DangerOSReload_%lu"
#define DANGER_LOADED_EVENT_FMT L"Local\\DangerOSLoaded_%lu"
#define DANGER_ENGINE4_EVENT_FMT L"Local\\DangerOSEngine4_%lu"
#define DANGER_ENGINE6_EVENT_FMT L"Local\\DangerOSEngine6_%lu"

/* style_flags bits (v0.6) */
#define DANGER_STYLE_BAND 1u   /* title strip, ribbon and address row painted in band_rgb (Windows 10) */
#define DANGER_STYLE_PILLS 2u  /* selection / hover rows drawn as rounded accent pills */

/* parts_off bits */
#define DANGER_PART_NAVPANE 1u
#define DANGER_PART_RIBBON 2u
#define DANGER_PART_STATUSBAR 4u
#define DANGER_PART_ADDRESS 8u

enum DangerOSMode {
    DANGER_MODE_BLUR = 0,
    DANGER_MODE_ACRYLIC = 1,
    DANGER_MODE_MICA = 2,     /* Windows 11 only; Windows 10 falls back to blur */
    DANGER_MODE_MICA_ALT = 3  /* Windows 11 22H2+ only; otherwise behaves like MICA */
};

#pragma pack(push, 4)
typedef struct DangerOSSharedConfig {
    uint32_t magic;             /* DANGER_MAGIC */
    uint32_t abi_version;       /* DANGER_ABI_VERSION */
    uint32_t size;              /* sizeof(DangerOSSharedConfig) */
    volatile uint32_t generation; /* seqlock counter, see above */
    uint32_t enabled;           /* 0/1 master switch */
    uint32_t mode;              /* enum DangerOSMode */
    uint32_t lite;              /* 0/1: cheapest effect, transparency + tint, no blur */
    uint32_t tint_auto;         /* 0/1: pick a neutral tint from the light/dark app theme */
    uint32_t tint_rgb;          /* 0x00RRGGBB, used when tint_auto == 0 */
    uint32_t opacity;           /* 0..100, strength of the tint layer */
    uint32_t clear_backgrounds; /* 0/1: make Explorer's opaque content backgrounds see-through */
    uint32_t glass_text;        /* 0/1: redraw text with correct alpha on cleared backgrounds */
    /* v0.4 (older daemons leave these 0, which keeps the v0.3 behaviour) */
    uint32_t glass_titlebar;    /* 0/1: Windows 10: shrink the solid caption band to the caption buttons */
    uint32_t parts_off;         /* DANGER_PART_* bits of see-through parts switched OFF (0 = all on) */
    uint32_t readability;       /* 0/1: soft text shadow on glass + minimum tint for "auto" */
    /* v0.6. A v0.5 daemon publishes size 64: the DLL then treats these as 0 (v0.5 behaviour). */
    uint32_t style_flags;       /* DANGER_STYLE_* */
    uint32_t accent_rgb;        /* 0x00RRGGBB, selection pills */
    uint32_t band_rgb;          /* 0x00RRGGBB, solid toolbar band */
    uint32_t shadow_alpha;      /* 0..255 text shadow strength (0 = the v0.5 default, 110) */
    uint32_t nav_shade;         /* 0..255 black over the navigation pane */
} DangerOSSharedConfig;
#define DANGER_SIZE_V05 64u
#pragma pack(pop)

#endif
