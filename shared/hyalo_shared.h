/*
 * hyalo_shared.h - the binary contract between hyalo.exe (Rust) and hyalo_glass.dll (C++).
 *
 * The user-facing config lives in %APPDATA%\Hyalo\config.toml and is parsed ONLY by the daemon.
 * The daemon publishes the parsed values into a small named shared-memory block so the DLL inside
 * explorer.exe never has to parse files. Mirror: daemon/src/shared.rs (keep both in sync).
 *
 * Signalling (all names live in the per-session "Local\" namespace):
 *   Local\HyaloConfig_v1        file mapping, HYALO_MAP_SIZE bytes, holds HyaloSharedConfig
 *   Local\HyaloReload_<pid>     auto-reset event created by the DLL inside explorer <pid>.
 *                               Its existence also means "the DLL is loaded in <pid>".
 *   Local\HyaloLoaded_<pid>     manual-reset event created by the daemon before injecting;
 *                               the DLL sets it once initialised.
 *   Local\HyaloEngine6_<pid>    created by a v0.6+ DLL (never signalled); hyalo.exe v0.6 asks for an
 *                               Explorer restart while an older engine is loaded.
 *   Local\HyaloEngine4_<pid>    created by a v0.4+ DLL (never signalled). If the reload event exists
 *                               but this one does not, Explorer still runs an older engine.
 *
 * Write protocol (seqlock): daemon sets generation to an odd value, writes the fields, then sets
 * generation to the next even value. Readers retry if generation is odd or changed while copying.
 */
#ifndef HYALO_SHARED_H
#define HYALO_SHARED_H

#include <stdint.h>

#define HYALO_MAGIC 0x4F4C4148u /* 'HALO' little-endian */
#define HYALO_ABI_VERSION 1u
#define HYALO_MAP_SIZE 4096u

#define HYALO_MAP_NAME L"Local\\HyaloConfig_v1"
#define HYALO_RELOAD_EVENT_FMT L"Local\\HyaloReload_%lu"
#define HYALO_LOADED_EVENT_FMT L"Local\\HyaloLoaded_%lu"
#define HYALO_ENGINE4_EVENT_FMT L"Local\\HyaloEngine4_%lu"
#define HYALO_ENGINE6_EVENT_FMT L"Local\\HyaloEngine6_%lu"

/* style_flags bits (v0.6) */
#define HYALO_STYLE_BAND 1u   /* title strip, ribbon and address row painted in band_rgb (Windows 10) */
#define HYALO_STYLE_PILLS 2u  /* selection / hover rows drawn as rounded accent pills */

/* parts_off bits */
#define HYALO_PART_NAVPANE 1u
#define HYALO_PART_RIBBON 2u
#define HYALO_PART_STATUSBAR 4u
#define HYALO_PART_ADDRESS 8u

enum HyaloMode {
    HYALO_MODE_BLUR = 0,
    HYALO_MODE_ACRYLIC = 1,
    HYALO_MODE_MICA = 2,     /* Windows 11 only; Windows 10 falls back to blur */
    HYALO_MODE_MICA_ALT = 3  /* Windows 11 22H2+ only; otherwise behaves like MICA */
};

#pragma pack(push, 4)
typedef struct HyaloSharedConfig {
    uint32_t magic;             /* HYALO_MAGIC */
    uint32_t abi_version;       /* HYALO_ABI_VERSION */
    uint32_t size;              /* sizeof(HyaloSharedConfig) */
    volatile uint32_t generation; /* seqlock counter, see above */
    uint32_t enabled;           /* 0/1 master switch */
    uint32_t mode;              /* enum HyaloMode */
    uint32_t lite;              /* 0/1: cheapest effect, transparency + tint, no blur */
    uint32_t tint_auto;         /* 0/1: pick a neutral tint from the light/dark app theme */
    uint32_t tint_rgb;          /* 0x00RRGGBB, used when tint_auto == 0 */
    uint32_t opacity;           /* 0..100, strength of the tint layer */
    uint32_t clear_backgrounds; /* 0/1: make Explorer's opaque content backgrounds see-through */
    uint32_t glass_text;        /* 0/1: redraw text with correct alpha on cleared backgrounds */
    /* v0.4 (older daemons leave these 0, which keeps the v0.3 behaviour) */
    uint32_t glass_titlebar;    /* 0/1: Windows 10: shrink the solid caption band to the caption buttons */
    uint32_t parts_off;         /* HYALO_PART_* bits of see-through parts switched OFF (0 = all on) */
    uint32_t readability;       /* 0/1: soft text shadow on glass + minimum tint for "auto" */
    /* v0.6. A v0.5 daemon publishes size 64: the DLL then treats these as 0 (v0.5 behaviour). */
    uint32_t style_flags;       /* HYALO_STYLE_* */
    uint32_t accent_rgb;        /* 0x00RRGGBB, selection pills */
    uint32_t band_rgb;          /* 0x00RRGGBB, solid toolbar band */
    uint32_t shadow_alpha;      /* 0..255 text shadow strength (0 = the v0.5 default, 110) */
    uint32_t nav_shade;         /* 0..255 black over the navigation pane */
} HyaloSharedConfig;
#define HYALO_SIZE_V05 64u
#pragma pack(pop)

#endif
