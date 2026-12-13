/*
 * danger_glass.dll - Danger OS's in-Explorer glass engine (v0.6).
 *
 * Copyright (c) 2026 Danger OS contributors. MIT License (see LICENSE).
 * Technique informed by studying ExplorerBlurMica (Maplespe, LGPL-3.0); no ExplorerBlurMica code is used.
 * Uses MinHook (BSD-2-Clause, see third_party/minhook/LICENSE.txt).
 *
 * Design rules (Explorer must never crash because of us):
 *   - DllMain does almost nothing: checks the host is explorer.exe, pins the module and starts
 *     one worker thread. Everything else happens on that thread.
 *   - Any init failure leaves the DLL inert (all detours pass straight through).
 *   - Every detour checks one atomic flag first and calls the original on any doubt.
 *   - No polling. The worker blocks on two kernel events (config reload, theme change).
 *   - The module is pinned and never unloaded. "Disable" restores windows and makes every
 *     detour a pass-through; a full unload happens when Explorer restarts.
 *
 * How the Windows 10 look is produced (v0.3):
 *   1. The folder window (CabinetWClass) gets an accent policy (blur / acrylic / transparent
 *      gradient) via SetWindowCompositionAttribute. DWM then shows the accent wherever the
 *      window's pixels are transparent (alpha 0).
 *      v0.3: on Windows 10 the frame is NOT extended into the client area any more. On Windows 10
 *      DWM paints an extended frame with the solid title-bar colour (black when active, #2B2B2B
 *      when inactive in dark mode) ON TOP of the accent, so every cleared pixel showed that colour
 *      instead of glass (v0.2's "solid black"). Explorer's own margins (title strip) are kept, and
 *      the accent blur rect is clipped to the visible frame (dwmapi #159, DwmUpdateAccentBlurRect)
 *      so blur no longer bleeds into the invisible resize borders. Windows 11 still extends the
 *      frame, which its system backdrops need.
 *   2. Explorer paints everything opaque, so we make its backgrounds paint black/alpha 0:
 *      - GetThemeColor(TMT_FILLCOLOR) returns black for the DirectUI views (ItemsView = file
 *        list, ExplorerNavPane, ExplorerStatusBar, ReadingPane, ProperTree). DirectUI then fills
 *        with black, which is transparent on glass. Open views are told to re-read their colours
 *        with WM_THEMECHANGED.
 *      - The navigation tree (SysTreeView32) gets a black background colour (TVM_SETBKCOLOR);
 *        the original colour is restored when the effect is turned off.
 *      - Rebar (address/navigation row), Header and a few other theme parts are not drawn.
 *      - Container windows (ShellTabWindowClass, DUIViewWndClassName, CtrlNotifySink, ribbon
 *        dock, ...) have their background fills cleared, including the erase inside BeginPaint.
 *      - Windows 10 ribbon (NetUIHWND, which also draws the title bar): full-width neutral
 *        background fills are cleared.
 *      - FillRect / PatBlt / ExtTextOut(ETO_OPAQUE) with Explorer's neutral background colours
 *        are cleared inside those windows' paints (safety net).
 *   3. GDI text drawn on cleared areas is redrawn with correct alpha (DrawThemeTextEx +
 *      DTT_COMPOSITED) so it stays readable.
 *
 * v0.4 additions:
 *   - Glass title bar (Windows 10, opt-in): Explorer extends the frame over the title strip AND the
 *     ribbon tab row; DWM paints that band with its translucent dark frame colour. We pass DWM a
 *     smaller top margin (the caption-button height from DWMWA_CAPTION_BUTTON_BOUNDS), so the tab
 *     row becomes normal client area and shows the glass. Caption buttons stay inside the band.
 *   - Per-part switches (nav pane, ribbon, status bar, address/search bar).
 *   - Address and search boxes: their big background parts become glass with a faint fill.
 *   - Readability: a soft 1 px shadow under glass text; "auto" tint keeps a minimum strength.
 *   - Live updates are cheap: tint/opacity/material changes only re-set the accent (no repaint).
 *
 * Diagnostics: %APPDATA%\DangerOS\dangeros.log (shared with DangerOS.exe). Only rare events are logged
 * (load, hooks, windows, first hit of each technique), never per paint.
 */
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <commctrl.h>
#include <uxtheme.h>
#include <dwmapi.h>
#include <atomic>
#include <cmath>
#include <cstdarg>
#include <cstdint>
#include <cstddef>
#include <cstdio>
#include <cstring>
#include <cwchar>

#include "MinHook.h"
#include "danger_shared.h"

// ---------------------------------------------------------------------------------------------
// Constants not present in every SDK / mingw header set
// ---------------------------------------------------------------------------------------------
namespace {

constexpr DWORD kDwmwaSystemBackdropType = 38;  // Win11 22621+
constexpr DWORD kDwmwaMicaEffect = 1029;        // Win11 22000 (undocumented)
constexpr DWORD kDwmsbtAuto = 0, kDwmsbtNone = 1, kDwmsbtMainWindow = 2, kDwmsbtTransient = 3,
                kDwmsbtTabbed = 4;
constexpr int kTmtFillColor = 3802;  // TMT_FILLCOLOR
constexpr UINT kTvmSetBkColor = 0x1100 + 29;  // TVM_SETBKCOLOR
constexpr UINT kTvmGetBkColor = 0x1100 + 31;  // TVM_GETBKCOLOR
// Windows 10 accent flags as used by ExplorerBlurMica on Windows 10: bits 0-1 = use GradientColor,
// 0xE00 (undocumented) is always set for acrylic and for untinted blur.
constexpr int kAccentFlagsTint = 3;
constexpr int kAccentFlagsWin10Extra = 0x0E00;
// Acrylic with a (near) zero tint alpha renders badly on Windows 10; keep a small minimum.
constexpr uint32_t kAcrylicMinAlpha = 20;  // ~8%
constexpr DWORD kDwmwaCaptionButtonBounds = 5;  // DWMWA_CAPTION_BUTTON_BOUNDS

enum AccentState : int {
    ACCENT_DISABLED = 0,
    ACCENT_ENABLE_GRADIENT = 1,
    ACCENT_ENABLE_TRANSPARENTGRADIENT = 2,
    ACCENT_ENABLE_BLURBEHIND = 3,
    ACCENT_ENABLE_ACRYLICBLURBEHIND = 4,
};
struct AccentPolicy {
    int AccentState;
    int AccentFlags;
    DWORD GradientColor;  // 0xAABBGGRR
    int AnimationId;
};
struct WindowCompositionAttribData {
    int Attrib;  // 19 = WCA_ACCENT_POLICY
    PVOID pvData;
    SIZE_T cbData;
};
constexpr int kWcaAccentPolicy = 19;

using SetWindowCompositionAttribute_t = BOOL(WINAPI*)(HWND, WindowCompositionAttribData*);
using RtlGetVersion_t = LONG(WINAPI*)(PRTL_OSVERSIONINFOW);
using GetThemeClass_t = HRESULT(WINAPI*)(HTHEME, LPWSTR, int);  // uxtheme ordinal 74 (undocumented)
using DwmUpdateAccentBlurRect_t = HRESULT(WINAPI*)(HWND, RECT*);  // dwmapi ordinal 159 (undocumented, Win10)
using SetWindowSubclass_t = BOOL(WINAPI*)(HWND, SUBCLASSPROC, UINT_PTR, DWORD_PTR);
using DefSubclassProc_t = LRESULT(WINAPI*)(HWND, UINT, WPARAM, LPARAM);
using RemoveWindowSubclass_t = BOOL(WINAPI*)(HWND, SUBCLASSPROC, UINT_PTR);

// ---------------------------------------------------------------------------------------------
// Global state
// ---------------------------------------------------------------------------------------------
HMODULE g_module = nullptr;
std::atomic<bool> g_started{false};
DWORD g_build = 0;

std::atomic<bool> g_active{false};       // effect on and init OK
std::atomic<bool> g_clearBg{false};      // clear_backgrounds && paint hooks OK
std::atomic<bool> g_glassText{false};    // glass_text && text hooks OK
std::atomic<bool> g_dark{false};         // apps use dark theme
std::atomic<uint32_t> g_paintTint{0};    // premultiplied BGRA painted under content, 0 = fully clear
std::atomic<HTHEME> g_textTheme{nullptr};
std::atomic<uint32_t> g_partsOff{0};     // DANGER_PART_* switched off
std::atomic<bool> g_glassTitle{false};   // Windows 10 glass title band
std::atomic<bool> g_readability{false};  // text shadow
inline bool PartOn(uint32_t bit) { return (g_partsOff.load(std::memory_order_relaxed) & bit) == 0; }
// v0.6 look (Gallery Dark): one-colour toolbar band, rounded selection pills, nav shade, shadow.
std::atomic<bool> g_band{false};          // Windows 10: paint title strip / ribbon / address row in g_bandRgb
std::atomic<bool> g_pills{false};         // selection / hover rows as rounded accent pills
std::atomic<uint32_t> g_bandRgb{0x1A1826};
std::atomic<uint32_t> g_accentRgb{0x4C8DFF};
std::atomic<uint32_t> g_shadowAlpha{110}; // readability shadow strength 0..255
std::atomic<uint32_t> g_navShade{0};      // 0..255 black over the navigation pane

bool g_paintHooksOk = false;
bool g_textHooksOk = false;
bool g_themeHooksOk = false;

SetWindowCompositionAttribute_t g_SetWCA = nullptr;
GetThemeClass_t g_GetThemeClass = nullptr;
DwmUpdateAccentBlurRect_t g_UpdateAccentRect = nullptr;  // Windows 10 only
SetWindowSubclass_t g_SetWindowSubclass = nullptr;
DefSubclassProc_t g_DefSubclassProc = nullptr;
RemoveWindowSubclass_t g_RemoveWindowSubclass = nullptr;
inline bool IsWin10() { return g_build < 22000; }

SRWLOCK g_cfgLock = SRWLOCK_INIT;
DangerOSSharedConfig g_cfg{};
bool g_haveCfg = false;

HANDLE g_map = nullptr;
const DangerOSSharedConfig* g_view = nullptr;

// ---------------------------------------------------------------------------------------------
// v0.4.1 CPU guard: per-feature counters (relaxed atomics, a few ns each) read by the watchdog
// in Worker every 10 s. They are logged only when something looks abnormal, so a runaway path
// shows up in dangeros.log by name. Backoff flags switch the offending feature off for the rest of
// this Explorer process (until Explorer restarts or the settings are changed by the user).
// ---------------------------------------------------------------------------------------------
enum Ctr : int {
    C_APPLY = 0,      // Apply() calls
    C_RELOAD,         // reload events handled
    C_SUBCLASS,       // WM_WINDOWPOSCHANGED handled in the accent subclass
    C_SUB_THROTTLED,  // ... skipped by the per-window rate limit / re-entrancy guard
    C_ACCENT_RECT,    // DwmUpdateAccentBlurRect actually called
    C_ACCENT_SKIP,    // ... skipped because the rect did not change
    C_EXTEND,         // DwmExtendFrameIntoClientArea sent by us
    C_EXTEND_SKIP,    // ... skipped because the margins did not change
    C_EXTEND_HOOK,    // Explorer's own DwmExtendFrameIntoClientArea calls
    C_WCA,            // SetWindowCompositionAttribute calls
    C_WCA_SKIP,       // ... skipped (same accent)
    C_PAINT,          // BeginPaint in folder-window threads (gated)
    C_TREE_SET,       // TVM_SETBKCOLOR sent
    C_REDRAW,         // RedrawWindow from Apply/Restore
    C_TEXT,           // glass text redraws
    C_LOG,            // log lines written
    C_PILL,           // v0.6: selection pills drawn
    C_COUNT
};
const char* const kCtrName[C_COUNT] = {"apply", "reload", "subclassPos", "subclassThrottled", "accentRect", "accentRectSkip",
                                       "extend", "extendSkip", "extendHook", "wca", "wcaSkip", "folderPaint", "treeSetBk",
                                       "redraw", "glassText", "log", "pill"};
std::atomic<uint32_t> g_ctr[C_COUNT];
inline void Count(Ctr c) { g_ctr[c].fetch_add(1, std::memory_order_relaxed); }

std::atomic<bool> g_offSubclass{false};   // backoff: accent subclass does nothing
std::atomic<bool> g_offTreeFix{false};    // backoff: no TVM_SETBKCOLOR
std::atomic<bool> g_offShadow{false};     // backoff: no readability shadow
std::atomic<bool> g_offClear{false};      // backoff: no background clearing / glass text
std::atomic<DWORD> g_applyGapMs{40};      // minimum gap between reload-driven applies

// ---------------------------------------------------------------------------------------------
// Log: %APPDATA%\DangerOS\dangeros.log. Rare events only. Each line is one appended WriteFile.
// ---------------------------------------------------------------------------------------------
wchar_t g_logPath[MAX_PATH] = {};
SRWLOCK g_logLock = SRWLOCK_INIT;
constexpr LONGLONG kLogMaxBytes = 4 * 1024 * 1024;

void InitLogPath() {
    wchar_t appdata[MAX_PATH];
    const DWORD n = GetEnvironmentVariableW(L"APPDATA", appdata, MAX_PATH);
    if (n == 0 || n >= MAX_PATH - 32) return;
    wchar_t dir[MAX_PATH];
    swprintf(dir, MAX_PATH, L"%ls\\DangerOS", appdata);
    CreateDirectoryW(dir, nullptr);
    swprintf(g_logPath, MAX_PATH, L"%ls\\dangeros.log", dir);
}

std::atomic<bool> g_logFull{false};
std::atomic<uint32_t> g_logSec{0};    // GetTickCount()/1000 of the current rate window
std::atomic<uint32_t> g_logInSec{0};  // lines written in that second

void Log(const char* fmt, ...) {
    if (!g_logPath[0] || g_logFull.load(std::memory_order_relaxed)) return;
    // Rate limit: at most 20 lines per second, whatever goes wrong (a log loop costs disk + CPU).
    {
        const uint32_t sec = GetTickCount() / 1000;
        if (g_logSec.exchange(sec, std::memory_order_relaxed) != sec) g_logInSec.store(0, std::memory_order_relaxed);
        if (g_logInSec.fetch_add(1, std::memory_order_relaxed) >= 20) return;
    }
    Count(C_LOG);
    char line[1024];
    SYSTEMTIME st;
    GetLocalTime(&st);
    int n = snprintf(line, sizeof(line), "%04u-%02u-%02u %02u:%02u:%02u.%03u [dll pid %lu tid %lu] ", st.wYear,
                     st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds,
                     static_cast<unsigned long>(GetCurrentProcessId()), static_cast<unsigned long>(GetCurrentThreadId()));
    if (n < 0 || n >= static_cast<int>(sizeof(line))) return;
    va_list ap;
    va_start(ap, fmt);
    int m = vsnprintf(line + n, sizeof(line) - n - 3, fmt, ap);
    va_end(ap);
    if (m < 0) return;
    n += (m < static_cast<int>(sizeof(line)) - n - 3) ? m : static_cast<int>(sizeof(line)) - n - 4;
    line[n++] = '\r';
    line[n++] = '\n';
    const DWORD saved = GetLastError();
    AcquireSRWLockExclusive(&g_logLock);
    HANDLE f = CreateFileW(g_logPath, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                           OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (f != INVALID_HANDLE_VALUE) {
        LARGE_INTEGER sz{};
        if (GetFileSizeEx(f, &sz) && sz.QuadPart < kLogMaxBytes) {
            DWORD w = 0;
            WriteFile(f, line, static_cast<DWORD>(n), &w, nullptr);
        } else {
            g_logFull.store(true);  // stop opening the file at all until Explorer restarts
        }
        CloseHandle(f);
    }
    ReleaseSRWLockExclusive(&g_logLock);
    SetLastError(saved);
}

// First-hit markers: each technique logs once per Explorer process when it first takes effect.
enum Hit : uint32_t {
    HIT_PAINT_CONTENT = 1u << 0,
    HIT_PAINT_CONTAINER = 1u << 1,
    HIT_PAINT_RIBBON = 1u << 2,
    HIT_CLR_FILL_CONTENT = 1u << 3,
    HIT_CLR_FILL_CONTAINER = 1u << 4,
    HIT_CLR_FILL_RIBBON = 1u << 5,
    HIT_CLR_ETO = 1u << 6,
    HIT_CLR_PATBLT = 1u << 7,
    HIT_THEMECOLOR = 1u << 8,
    HIT_TREE_BK = 1u << 9,
    HIT_THEMEBG = 1u << 10,
    HIT_GLASS_TEXT = 1u << 11,
    HIT_GLASS_ETO = 1u << 12,
    HIT_WIN10_FRAME = 1u << 13,
    HIT_ACCENT_RECT = 1u << 14,
    HIT_SUBCLASS = 1u << 15,
    HIT_CONTENT_DC = 1u << 16,
    HIT_EXTEND_PASS = 1u << 17,
    HIT_TITLE_BAND = 1u << 18,
    HIT_ADDRESS = 1u << 19,
    HIT_SHADOW = 1u << 20,
    HIT_ADDRESS_BG = 1u << 21,
    HIT_BAND_FILL = 1u << 22,
    HIT_BAND_PREFILL = 1u << 23,
    HIT_PILL = 1u << 24,
    HIT_NAV_SHADE = 1u << 25,
    HIT_CAPTION_GAP = 1u << 26,
};
std::atomic<uint32_t> g_hits{0};
void LogOnce(uint32_t bit, const char* what) {
    if (g_hits.load(std::memory_order_relaxed) & bit) return;
    if (g_hits.fetch_or(bit) & bit) return;
    Log("first hit: %s", what);
}

void Narrow(const wchar_t* w, char* out, int cap) {
    int i = 0;
    for (; w && w[i] && i < cap - 1; ++i) out[i] = (w[i] < 128) ? static_cast<char>(w[i]) : '?';
    out[i] = 0;
}

// ---------------------------------------------------------------------------------------------
// Managed window table (top-level CabinetWClass windows). Fixed size, no allocations.
// ---------------------------------------------------------------------------------------------
struct WinEntry {
    HWND hwnd;
    DWORD tid;           // UI thread that owns the window
    bool hasMargins;
    MARGINS margins;     // what Explorer last asked for
    bool hasBackdrop;
    DWORD backdrop;      // what Explorer last asked for (attr 38)
    bool hasMica;
    BOOL mica;           // what Explorer last asked for (attr 1029)
    bool logged;         // child classes dumped to the log
    bool subclassed;     // Windows 10 accent-rect subclass installed (on the owner thread)
    // v0.4.1 compare-before-set: what we last sent, so unchanged values are never re-sent.
    bool hasAccentRc;
    RECT accentRc;
    bool hasSent;
    MARGINS sent;        // margins we last passed to DWM
    bool hasAccent;
    int accState, accFlags;
    DWORD accColor;
    DWORD subSec;        // per-window subclass rate limit window (GetTickCount)
    int subN;
};
constexpr int kMaxWindows = 256;
WinEntry g_wins[kMaxWindows];
SRWLOCK g_winLock = SRWLOCK_INIT;
std::atomic<uint32_t> g_winGen{1};  // bumped when the table changes (thread-gate cache)

bool ClassIs(HWND hwnd, const wchar_t* name) {
    wchar_t cls[64];
    if (!hwnd || GetClassNameW(hwnd, cls, 64) <= 0) return false;
    return wcscmp(cls, name) == 0;
}
bool IsCabinetClass(HWND hwnd) { return ClassIs(hwnd, L"CabinetWClass"); }

bool IsManaged(HWND hwnd) {
    if (!hwnd) return false;
    bool found = false;
    AcquireSRWLockShared(&g_winLock);
    for (int i = 0; i < kMaxWindows; ++i) {
        if (g_wins[i].hwnd == hwnd) { found = true; break; }
    }
    ReleaseSRWLockShared(&g_winLock);
    return found;
}

// Adds hwnd (or refreshes a stale slot with the same handle). Returns false if the table is full.
bool AddManaged(HWND hwnd, bool* isNew = nullptr) {
    if (!hwnd) return false;
    bool ok = false, added = false;
    const DWORD tid = GetWindowThreadProcessId(hwnd, nullptr);
    AcquireSRWLockExclusive(&g_winLock);
    int freeSlot = -1;
    for (int i = 0; i < kMaxWindows; ++i) {
        if (g_wins[i].hwnd == hwnd) { ok = true; break; }
        if (freeSlot < 0 && (g_wins[i].hwnd == nullptr || !IsWindow(g_wins[i].hwnd))) freeSlot = i;
    }
    if (!ok && freeSlot >= 0) {
        g_wins[freeSlot] = WinEntry{};
        g_wins[freeSlot].hwnd = hwnd;
        g_wins[freeSlot].tid = tid;
        ok = added = true;
    }
    ReleaseSRWLockExclusive(&g_winLock);
    if (added) g_winGen.fetch_add(1);
    if (isNew) *isNew = added;
    return ok;
}

template <class F>
void WithEntry(HWND hwnd, F&& f) {
    AcquireSRWLockExclusive(&g_winLock);
    for (int i = 0; i < kMaxWindows; ++i) {
        if (g_wins[i].hwnd == hwnd) { f(g_wins[i]); break; }
    }
    ReleaseSRWLockExclusive(&g_winLock);
}

int SnapshotManaged(HWND* out, int cap) {
    int n = 0;
    bool pruned = false;
    AcquireSRWLockExclusive(&g_winLock);
    for (int i = 0; i < kMaxWindows; ++i) {
        HWND h = g_wins[i].hwnd;
        if (!h) continue;
        if (!IsWindow(h)) { g_wins[i] = WinEntry{}; pruned = true; continue; }  // prune closed windows
        if (n < cap) out[n++] = h;
    }
    ReleaseSRWLockExclusive(&g_winLock);
    if (pruned) g_winGen.fetch_add(1);
    return n;
}

// Does the calling thread own a managed folder window? Cached per thread, refreshed when the
// table changes. Used to keep theme-level tweaks away from the taskbar, desktop and Start.
struct ThreadGateCache {
    uint32_t gen;
    int value;
};
thread_local ThreadGateCache t_gate;

bool ThreadGate() {
    const uint32_t gen = g_winGen.load(std::memory_order_relaxed);
    if (t_gate.gen == gen) return t_gate.value != 0;
    const DWORD tid = GetCurrentThreadId();
    bool v = false;
    AcquireSRWLockShared(&g_winLock);
    for (int i = 0; i < kMaxWindows; ++i) {
        if (g_wins[i].hwnd && g_wins[i].tid == tid) { v = true; break; }
    }
    ReleaseSRWLockShared(&g_winLock);
    t_gate.gen = gen;
    t_gate.value = v ? 1 : 0;
    return v;
}

// ---------------------------------------------------------------------------------------------
// Originals (trampolines). When a hook failed, these point at the real API.
// ---------------------------------------------------------------------------------------------
using CreateWindowExW_t = HWND(WINAPI*)(DWORD, LPCWSTR, LPCWSTR, DWORD, int, int, int, int, HWND, HMENU, HINSTANCE, LPVOID);
using BeginPaint_t = HDC(WINAPI*)(HWND, LPPAINTSTRUCT);
using EndPaint_t = BOOL(WINAPI*)(HWND, const PAINTSTRUCT*);
using FillRect_t = int(WINAPI*)(HDC, const RECT*, HBRUSH);
using PatBlt_t = BOOL(WINAPI*)(HDC, int, int, int, int, DWORD);
using ExtTextOutW_t = BOOL(WINAPI*)(HDC, int, int, UINT, const RECT*, LPCWSTR, UINT, const INT*);
using DrawTextW_t = int(WINAPI*)(HDC, LPCWSTR, int, LPRECT, UINT);
using DrawTextExW_t = int(WINAPI*)(HDC, LPWSTR, int, LPRECT, UINT, LPDRAWTEXTPARAMS);
using DrawThemeText_t = HRESULT(WINAPI*)(HTHEME, HDC, int, int, LPCWSTR, int, DWORD, DWORD, LPCRECT);
using DrawThemeTextEx_t = HRESULT(WINAPI*)(HTHEME, HDC, int, int, LPCWSTR, int, DWORD, LPRECT, const DTTOPTS*);
using GetThemeColor_t = HRESULT(WINAPI*)(HTHEME, int, int, int, COLORREF*);
using DrawThemeBackground_t = HRESULT(WINAPI*)(HTHEME, HDC, int, int, LPCRECT, LPCRECT);
using DrawThemeBackgroundEx_t = HRESULT(WINAPI*)(HTHEME, HDC, int, int, LPCRECT, const DTBGOPTS*);
using DwmExtendFrameIntoClientArea_t = HRESULT(WINAPI*)(HWND, const MARGINS*);
using DwmSetWindowAttribute_t = HRESULT(WINAPI*)(HWND, DWORD, LPCVOID, DWORD);

CreateWindowExW_t o_CreateWindowExW = nullptr;
BeginPaint_t o_BeginPaint = nullptr;
EndPaint_t o_EndPaint = nullptr;
FillRect_t o_FillRect = nullptr;
PatBlt_t o_PatBlt = nullptr;
ExtTextOutW_t o_ExtTextOutW = nullptr;
DrawTextW_t o_DrawTextW = nullptr;
DrawTextExW_t o_DrawTextExW = nullptr;
DrawThemeText_t o_DrawThemeText = nullptr;
DrawThemeTextEx_t o_DrawThemeTextEx = nullptr;
GetThemeColor_t o_GetThemeColor = nullptr;
DrawThemeBackground_t o_DrawThemeBackground = nullptr;
DrawThemeBackgroundEx_t o_DrawThemeBackgroundEx = nullptr;
DwmExtendFrameIntoClientArea_t o_DwmExtendFrameIntoClientArea = nullptr;
DwmSetWindowAttribute_t o_DwmSetWindowAttribute = nullptr;
using BeginBufferedPaint_t = HPAINTBUFFER(WINAPI*)(HDC, const RECT*, BP_BUFFERFORMAT, BP_PAINTPARAMS*, HDC*);
BeginBufferedPaint_t o_BeginBufferedPaint = nullptr;

// ---------------------------------------------------------------------------------------------
// Per-thread paint context. Only trivially-constructible data (safe with any TLS model).
// ---------------------------------------------------------------------------------------------
enum PaintKind : unsigned char {
    PK_NONE = 0,
    PK_CONTENT = 1,    // DirectUIHWND, SysTreeView32, toolbars: clear background-coloured fills only
    PK_CONTAINER = 2,  // windows that only paint a background behind their children: clear all fills
    PK_RIBBON = 3,     // Windows 10 ribbon (NetUIHWND, also draws the title bar): clear wide neutral fills
    PK_ADDRESS = 4,    // address / search boxes: like CONTENT, plus their big theme backgrounds become glass
};
struct PaintCtx {
    HWND hwnd[8];
    unsigned char kind[8];
    int width[8];    // client width of the painted window (ribbon heuristic)
    int height[8];   // client height (address-box heuristic)
    unsigned char band[8];   // v0.6: this paint is part of the toolbar band
    unsigned char shade[8];  // v0.6: this paint is the navigation pane (shade instead of clear)
    RECT cap[8];             // v0.6: caption-button area in this window's client coords (band gap)
    int depth;
    int inText;      // re-entrancy guard for text detours
    int bpInit;      // BufferedPaintInit called on this thread
    int inPill;      // re-entrancy guard for pill drawing
};
thread_local PaintCtx t_paint;

// Is hwnd inside the address band or the search band (up to 6 parents)?
bool InAddressArea(HWND hwnd) {
    HWND h = hwnd;
    for (int i = 0; i < 6 && h; ++i) {
        wchar_t c[64];
        if (GetClassNameW(h, c, 64) > 0 &&
            (wcscmp(c, L"Address Band Root") == 0 || wcscmp(c, L"UniversalSearchBand") == 0 || wcscmp(c, L"Search Box") == 0))
            return true;
        h = GetParent(h);
    }
    return false;
}

// v0.6: is hwnd part of the top toolbar (ribbon, navigation/address bar, search box)?
bool InBandArea(HWND hwnd) {
    HWND h = hwnd;
    for (int i = 0; i < 6 && h; ++i) {
        wchar_t c[64];
        if (GetClassNameW(h, c, 64) > 0 &&
            (wcscmp(c, L"ReBarWindow32") == 0 || wcscmp(c, L"Address Band Root") == 0 || wcscmp(c, L"UniversalSearchBand") == 0 ||
             wcscmp(c, L"NetUIHWND") == 0 || wcsncmp(c, L"UIRibbon", 8) == 0 || wcscmp(c, L"TravelBand") == 0))
            return true;
        h = GetParent(h);
    }
    return false;
}

bool IsNavPaneWindow(HWND hwnd) {
    wchar_t c[64];
    if (GetClassNameW(hwnd, c, 64) <= 0) return false;
    return wcscmp(c, L"SysTreeView32") == 0 || wcscmp(c, L"NamespaceTreeControl") == 0;
}

PaintKind ClassifyPaintWindow(HWND hwnd) {
    wchar_t cls[64];
    if (GetClassNameW(hwnd, cls, 64) <= 0) return PK_NONE;
    const bool nav = PartOn(DANGER_PART_NAVPANE), ribbon = PartOn(DANGER_PART_RIBBON), addr = PartOn(DANGER_PART_ADDRESS);
    if (!nav && (wcscmp(cls, L"SysTreeView32") == 0 || wcscmp(cls, L"NamespaceTreeControl") == 0)) return PK_NONE;
    if (!ribbon && (wcscmp(cls, L"NetUIHWND") == 0 || wcsncmp(cls, L"UIRibbon", 8) == 0)) return PK_NONE;
    static const wchar_t* const addrCls[] = {L"msctls_progress32", L"Breadcrumb Parent", L"ComboBoxEx32", L"ComboBox",
                                             L"Edit", L"SearchEditBoxWrapperClass", L"DirectUIHWND", L"ToolbarWindow32"};
    if (addr) {
        for (const wchar_t* c : addrCls)
            if (wcscmp(cls, c) == 0 && InAddressArea(hwnd)) return PK_ADDRESS;
    }
    static const wchar_t* const content[] = {L"DirectUIHWND", L"SysTreeView32", L"SHELLDLL_DefView",
                                             L"ToolbarWindow32", L"Breadcrumb Parent"};
    static const wchar_t* const container[] = {L"CabinetWClass", L"ShellTabWindowClass", L"DUIViewWndClassName",
                                               L"CtrlNotifySink", L"NamespaceTreeControl", L"WorkerW",
                                               L"ReBarWindow32", L"UIRibbonCommandBarDock", L"UIRibbonCommandBar",
                                               L"UIRibbonWorkPane", L"Address Band Root"};
    for (const wchar_t* c : content)
        if (wcscmp(cls, c) == 0) return PK_CONTENT;
    for (const wchar_t* c : container)
        if (wcscmp(cls, c) == 0) return PK_CONTAINER;
    if (wcscmp(cls, L"NetUIHWND") == 0) return PK_RIBBON;
    return PK_NONE;
}

inline int TopKind() {
    const int d = t_paint.depth;
    if (d <= 0 || d > 8 || !g_clearBg.load(std::memory_order_relaxed)) return PK_NONE;
    return t_paint.kind[d - 1];
}
inline bool Gated() { return TopKind() != PK_NONE; }
inline bool InAddressPaint() { return TopKind() == PK_ADDRESS; }

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------
bool ReadDarkMode() {
    DWORD v = 1, cb = sizeof(v);
    if (RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
                     L"AppsUseLightTheme", RRF_RT_REG_DWORD, nullptr, &v, &cb) != ERROR_SUCCESS)
        return false;
    return v == 0;
}

DWORD GetBuild(DWORD* ubrOut) {
    HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
    if (!ntdll) return 0;
    auto fn = reinterpret_cast<RtlGetVersion_t>(reinterpret_cast<void*>(GetProcAddress(ntdll, "RtlGetVersion")));
    if (!fn) return 0;
    RTL_OSVERSIONINFOW vi{};
    vi.dwOSVersionInfoSize = sizeof(vi);
    if (fn(&vi) != 0) return 0;
    if (ubrOut) {
        DWORD ubr = 0, cb = sizeof(ubr);
        if (RegGetValueW(HKEY_LOCAL_MACHINE, L"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", L"UBR", RRF_RT_REG_DWORD,
                         nullptr, &ubr, &cb) == ERROR_SUCCESS)
            *ubrOut = ubr;
    }
    if (vi.dwMajorVersion != 10) return 0;
    return vi.dwBuildNumber;
}

bool ReadSharedConfig(DangerOSSharedConfig* out) {
    if (!g_view) {
        if (!g_map) g_map = OpenFileMappingW(FILE_MAP_READ, FALSE, DANGER_MAP_NAME);
        if (!g_map) return false;
        g_view = static_cast<const DangerOSSharedConfig*>(MapViewOfFile(g_map, FILE_MAP_READ, 0, 0, DANGER_MAP_SIZE));
        if (!g_view) return false;
    }
    for (int attempt = 0; attempt < 16; ++attempt) {
        const uint32_t g1 = g_view->generation;
        MemoryBarrier();
        if (g1 & 1u) { YieldProcessor(); continue; }
        DangerOSSharedConfig tmp;
        std::memcpy(&tmp, const_cast<const DangerOSSharedConfig*>(g_view), sizeof(tmp));
        MemoryBarrier();
        const uint32_t g2 = g_view->generation;
        if (g1 != g2) continue;
        if (tmp.magic != DANGER_MAGIC || tmp.abi_version != DANGER_ABI_VERSION || tmp.size < DANGER_SIZE_V05)
            return false;
        if (tmp.size < sizeof(DangerOSSharedConfig)) {  // v0.5 daemon: no v0.6 fields
            std::memset(reinterpret_cast<char*>(&tmp) + DANGER_SIZE_V05, 0, sizeof(tmp) - DANGER_SIZE_V05);
        }
        if (tmp.mode > DANGER_MODE_MICA_ALT) tmp.mode = DANGER_MODE_ACRYLIC;
        if (tmp.opacity > 100) tmp.opacity = 100;
        *out = tmp;
        return true;
    }
    return false;
}

inline uint32_t RgbOf(const DangerOSSharedConfig& c, bool dark) {
    if (c.tint_auto) return dark ? 0x161D29u : 0xF2F5F9u;  // keep in sync with daemon/ui/src/config.rs
    return c.tint_rgb & 0xFFFFFFu;
}
inline DWORD ToAbgr(uint32_t rgb, uint32_t a) {  // AccentPolicy.GradientColor
    const uint32_t r = (rgb >> 16) & 0xFF, g = (rgb >> 8) & 0xFF, b = rgb & 0xFF;
    return (a << 24) | (b << 16) | (g << 8) | r;
}
inline uint32_t ToPremulBgra(uint32_t rgb, uint32_t a) {  // 32bpp DIB pixel, premultiplied
    const uint32_t r = ((rgb >> 16) & 0xFF) * a / 255, g = ((rgb >> 8) & 0xFF) * a / 255, b = (rgb & 0xFF) * a / 255;
    return (a << 24) | (r << 16) | (g << 8) | b;
}

// When false (live slider updates), SetAccent skips the call if the window already has exactly
// this accent. Apply() sets it per call; everything else always sends.
thread_local bool t_accentForce = true;
struct AccentForceScope {
    bool prev;
    explicit AccentForceScope(bool f) : prev(t_accentForce) { t_accentForce = f; }
    ~AccentForceScope() { t_accentForce = prev; }
};

bool SetAccent(HWND hwnd, int state, DWORD abgr, DWORD* err = nullptr, int flags = 2) {
    if (!g_SetWCA) { if (err) *err = ERROR_PROC_NOT_FOUND; return false; }
    const int fl = state == ACCENT_DISABLED ? 0 : flags;
    bool same = false;
    WithEntry(hwnd, [&](WinEntry& e) {
        same = e.hasAccent && e.accState == state && e.accFlags == fl && e.accColor == abgr;
        e.hasAccent = true;
        e.accState = state;
        e.accFlags = fl;
        e.accColor = abgr;
    });
    if (same && !t_accentForce) {
        Count(C_WCA_SKIP);
        if (err) *err = 0;
        return true;
    }
    Count(C_WCA);
    AccentPolicy ap{state, fl, abgr, 0};
    WindowCompositionAttribData d{kWcaAccentPolicy, &ap, sizeof(ap)};
    SetLastError(0);
    const bool ok = g_SetWCA(hwnd, &d) != FALSE;
    if (err) *err = ok ? 0 : GetLastError();
    return ok;
}

HRESULT RealSetAttr(HWND h, DWORD a, LPCVOID p, DWORD cb) {
    return o_DwmSetWindowAttribute ? o_DwmSetWindowAttribute(h, a, p, cb) : E_FAIL;
}
HRESULT RealExtend(HWND h, const MARGINS* m) {
    Count(C_EXTEND);
    WithEntry(h, [&](WinEntry& e) { e.sent = *m; e.hasSent = true; });
    return o_DwmExtendFrameIntoClientArea ? o_DwmExtendFrameIntoClientArea(h, m) : E_FAIL;
}
// Sends margins only if they differ from what DWM already has from us (or force).
HRESULT ExtendIfChanged(HWND h, const MARGINS* m, bool force) {
    bool same = false;
    WithEntry(h, [&](WinEntry& e) { same = e.hasSent && std::memcmp(&e.sent, m, sizeof(MARGINS)) == 0; });
    if (same && !force) { Count(C_EXTEND_SKIP); return S_OK; }
    return RealExtend(h, m);
}

// Windows 10: clip the accent (blur/acrylic) to the visible frame. Without this DWM also draws it
// in the invisible resize borders, which shows as a translucent band around the window.
void UpdateAccentRect(HWND hwnd, bool force = false) {
    if (!g_UpdateAccentRect || !IsWin10() || !hwnd) return;
    RECT wr, fr;
    if (!GetWindowRect(hwnd, &wr)) return;
    if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &fr, sizeof(fr)))) return;
    RECT rc{fr.left - wr.left, fr.top - wr.top, fr.right - wr.left, fr.bottom - wr.top};
    if (rc.right <= rc.left || rc.bottom <= rc.top) return;
    // Compare-before-set: a move (same size) or a repeated WM_WINDOWPOSCHANGED keeps the same
    // window-relative rect, so DWM is not poked again (v0.4 re-sent it on every notification).
    bool same = false;
    WithEntry(hwnd, [&](WinEntry& e) {
        same = e.hasAccentRc && EqualRect(&e.accentRc, &rc);
        e.accentRc = rc;
        e.hasAccentRc = true;
    });
    if (same && !force) { Count(C_ACCENT_SKIP); return; }
    Count(C_ACCENT_RECT);
    const HRESULT hr = g_UpdateAccentRect(hwnd, &rc);
    if (!(g_hits.load(std::memory_order_relaxed) & HIT_ACCENT_RECT)) {
        char buf[128];
        snprintf(buf, sizeof(buf), "accent blur rect clipped to visible frame (%ld,%ld,%ld,%ld) hr=0x%08lx", rc.left,
                 rc.top, rc.right, rc.bottom, static_cast<unsigned long>(hr));
        LogOnce(HIT_ACCENT_RECT, buf);
    }
}

// Windows 10 glass title band: the top margin DWM gets is cut down to the caption buttons'
// bottom edge (in client coordinates). Returns false when it cannot be measured.
bool CaptionBandHeight(HWND hwnd, int* out) {
    RECT b{};
    if (FAILED(DwmGetWindowAttribute(hwnd, kDwmwaCaptionButtonBounds, &b, sizeof(b)))) return false;
    RECT wr{};
    if (!GetWindowRect(hwnd, &wr)) return false;
    POINT p{0, 0};
    if (!ClientToScreen(hwnd, &p)) return false;
    const int clientTop = p.y - wr.top;  // client origin in window coordinates
    const int h = b.bottom - clientTop;
    if (b.bottom <= b.top || h < 8 || h > 200) return false;
    *out = h;
    return true;
}

MARGINS EffectiveWin10Margins(HWND hwnd, const MARGINS& explorer) {
    MARGINS m = explorer;
    if (!IsWin10() || !g_active.load(std::memory_order_relaxed) || !g_glassTitle.load(std::memory_order_relaxed)) return m;
    if (m.cyTopHeight <= 0) return m;  // -1 (sheet of glass) or 0: leave alone
    int h = 0;
    if (CaptionBandHeight(hwnd, &h) && h < m.cyTopHeight) {
        if (!(g_hits.load(std::memory_order_relaxed) & HIT_TITLE_BAND)) {
            char buf[160];
            snprintf(buf, sizeof(buf), "glass title band: top margin %d -> %d (caption buttons)", m.cyTopHeight, h);
            LogOnce(HIT_TITLE_BAND, buf);
        }
        m.cyTopHeight = h;
    }
    return m;
}

// Re-sends Explorer's last margins (adjusted) to DWM, e.g. after the title-bar switch or a resize.
void ReassertWin10Margins(HWND hwnd) {
    if (!IsWin10()) return;
    MARGINS m{};
    bool have = false;
    WithEntry(hwnd, [&](WinEntry& e) { if (e.hasMargins) { m = e.margins; have = true; } });
    if (!have) return;
    const MARGINS eff = EffectiveWin10Margins(hwnd, m);
    ExtendIfChanged(hwnd, &eff, false);
}

// Runs on the folder window's own thread. Re-clips the accent rect after size/state changes.
thread_local int t_inSubclass;  // re-entrancy guard: our DWM calls must not recurse into us
LRESULT CALLBACK AccentSubclassProc(HWND h, UINT msg, WPARAM wp, LPARAM lp, UINT_PTR id, DWORD_PTR) {
    const LRESULT r = g_DefSubclassProc(h, msg, wp, lp);
    if (msg == WM_WINDOWPOSCHANGED && lp && g_active.load(std::memory_order_relaxed) &&
        !g_offSubclass.load(std::memory_order_relaxed)) {
        const auto* pos = reinterpret_cast<const WINDOWPOS*>(lp);
        if (!(pos->flags & SWP_NOSIZE) || (pos->flags & (SWP_FRAMECHANGED | SWP_SHOWWINDOW))) {
            // Per-window rate limit: a real resize drag is ~60-120 notifications/s; anything
            // re-entrant or above 150/s is a feedback loop, so we stop feeding it.
            bool allow = t_inSubclass == 0;
            if (allow) {
                const DWORD now = GetTickCount();
                WithEntry(h, [&](WinEntry& e) {
                    if (now - e.subSec >= 1000) { e.subSec = now; e.subN = 0; }
                    if (++e.subN > 150) allow = false;
                });
            }
            if (!allow) {
                Count(C_SUB_THROTTLED);
            } else {
                Count(C_SUBCLASS);
                ++t_inSubclass;
                UpdateAccentRect(h);
                if (g_glassTitle.load(std::memory_order_relaxed)) ReassertWin10Margins(h);  // maximise moves the buttons
                --t_inSubclass;
            }
        }
    } else if (msg == WM_NCDESTROY && g_RemoveWindowSubclass) {
        g_RemoveWindowSubclass(h, AccentSubclassProc, id);
    }
    return r;
}

// Called from paint detours on the window's thread: installs the subclass once per window.
thread_local HWND t_lastSubclassed;  // cheap per-paint skip
void EnsureAccentSubclass(HWND root) {
    if (root == t_lastSubclassed) return;
    if (!g_UpdateAccentRect || !g_SetWindowSubclass || !g_DefSubclassProc || !IsWin10()) return;
    if (GetWindowThreadProcessId(root, nullptr) != GetCurrentThreadId()) return;
    bool need = false;
    WithEntry(root, [&](WinEntry& e) { if (!e.subclassed) { e.subclassed = true; need = true; } });
    if (!need) { t_lastSubclassed = root; return; }
    const BOOL ok = g_SetWindowSubclass(root, AccentSubclassProc, 0x48594C4F /* 'HYLO' */, 0);
    if (ok) { t_lastSubclassed = root; UpdateAccentRect(root, true); }
    LogOnce(HIT_SUBCLASS, ok ? "accent-rect subclass installed on folder window (Windows 10)"
                             : "accent-rect subclass FAILED (blur may show in the resize borders)");
}

// ---------------------------------------------------------------------------------------------
// Child windows: dump classes once (diagnostics) and tell DirectUI views to re-read theme colours.
// ---------------------------------------------------------------------------------------------
struct ChildScan {
    char classes[700];
    int len;
    int count;
    HWND dui[32];
    int nDui;
    HWND trees[8];
    int nTrees;
    bool collect;
};

BOOL CALLBACK ChildScanProc(HWND h, LPARAM lp) {
    auto* s = reinterpret_cast<ChildScan*>(lp);
    wchar_t cls[64];
    if (GetClassNameW(h, cls, 64) <= 0) return TRUE;
    ++s->count;
    if (wcscmp(cls, L"DirectUIHWND") == 0 && s->nDui < 32) s->dui[s->nDui++] = h;
    if (wcscmp(cls, L"SysTreeView32") == 0 && s->nTrees < 8) s->trees[s->nTrees++] = h;
    if (s->collect) {
        char a[64];
        Narrow(cls, a, 64);
        // unique class names only
        char key[70];
        snprintf(key, sizeof(key), "%s,", a);
        if (!strstr(s->classes, key)) {
            const int need = static_cast<int>(strlen(key));
            if (s->len + need < static_cast<int>(sizeof(s->classes)) - 1) {
                memcpy(s->classes + s->len, key, need);
                s->len += need;
                s->classes[s->len] = 0;
            }
        }
    }
    return TRUE;
}

void RefreshChildren(HWND root, bool logClasses) {
    ChildScan s{};
    s.collect = logClasses;
    EnumChildWindows(root, ChildScanProc, reinterpret_cast<LPARAM>(&s));
    if (logClasses)
        Log("window %p children=%d DirectUIHWND=%d SysTreeView32=%d classes: %s", static_cast<void*>(root), s.count, s.nDui,
            s.nTrees, s.classes);
    // DirectUI caches theme colours; WM_THEMECHANGED makes it re-read them through our hook.
    for (int i = 0; i < s.nDui; ++i) PostMessageW(s.dui[i], WM_THEMECHANGED, 0, 0);
}

// ---------------------------------------------------------------------------------------------
// Apply / restore one window. Safe to call from any thread of this process.
// ---------------------------------------------------------------------------------------------
void Restore(HWND hwnd) {
    WinEntry e{};
    bool have = false;
    WithEntry(hwnd, [&](WinEntry& w) { e = w; have = true; });
    if (!have) return;
    AccentForceScope fs(true);
    SetAccent(hwnd, ACCENT_DISABLED, 0);
    WithEntry(hwnd, [&](WinEntry& w) { w.hasAccentRc = false; w.hasSent = false; });
    if (g_build >= 22621) {
        DWORD v = e.hasBackdrop ? e.backdrop : kDwmsbtAuto;
        RealSetAttr(hwnd, kDwmwaSystemBackdropType, &v, sizeof(v));
    } else if (g_build >= 22000) {
        BOOL v = e.hasMica ? e.mica : FALSE;
        RealSetAttr(hwnd, kDwmwaMicaEffect, &v, sizeof(v));
    }
    if (e.hasMargins) {
        RealExtend(hwnd, &e.margins);
    } else if (!IsWin10()) {  // Windows 10: v0.3 never changes the margins, so leave them alone
        MARGINS m{0, 0, 0, 0};
        RealExtend(hwnd, &m);
    }
    RefreshChildren(hwnd, false);
    Count(C_REDRAW);
    RedrawWindow(hwnd, nullptr, nullptr, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
}

void Apply(HWND hwnd, bool repaint = true) {
    if (!hwnd || !IsWindow(hwnd)) return;
    Count(C_APPLY);
    DangerOSSharedConfig c{};
    bool have;
    AcquireSRWLockShared(&g_cfgLock);
    have = g_haveCfg;
    c = g_cfg;
    ReleaseSRWLockShared(&g_cfgLock);
    if (!have || !c.enabled || !g_active.load()) { Restore(hwnd); return; }

    bool firstTime = false;
    WithEntry(hwnd, [&](WinEntry& w) { firstTime = !w.logged; w.logged = true; });
    const bool force = repaint || firstTime;
    AccentForceScope fs(force);  // live updates: only re-send the accent if it actually changed

    const bool dark = g_dark.load();
    uint32_t rgb = RgbOf(c, dark);
    uint32_t alpha = c.opacity * 255u / 100u;
    // Readability: "auto" never gets thinner than 30%, Lite (no blur) never thinner than 50%.
    if (c.readability) {
        if (c.lite && alpha < 128) alpha = 128;
        else if (c.tint_auto && alpha < 77) alpha = 77;
    }
    const bool win11 = g_build >= 22000;
    const bool win11Backdrop = g_build >= 22621;
    const bool win10 = !win11;

    HRESULT hrExt = S_OK;
    if (win11) {
        // Windows 11 system backdrops need the frame over the whole window.
        MARGINS all{-1, -1, -1, -1};
        hrExt = ExtendIfChanged(hwnd, &all, force);
        if (FAILED(hrExt)) {  // DWM not cooperating: leave the window alone
            Log("apply %p: DwmExtendFrameIntoClientArea(-1) failed hr=0x%08lx; window left alone",
                static_cast<void*>(hwnd), static_cast<unsigned long>(hrExt));
            return;
        }
    } else {
        // Windows 10: an extended frame is painted by DWM in the solid title-bar colour on top of
        // the accent, so the client area must NOT be extended. Keep Explorer's own margins.
        MARGINS m{};
        bool have = false;
        WithEntry(hwnd, [&](WinEntry& e) { if (e.hasMargins) { m = e.margins; have = true; } });
        MARGINS eff = m;
        if (have) {
            eff = EffectiveWin10Margins(hwnd, m);
            hrExt = ExtendIfChanged(hwnd, &eff, force);
        }
        char buf[200];
        snprintf(buf, sizeof(buf),
                 "Windows 10 frame: client area not extended (Explorer margins %s l%d r%d t%d b%d, sent t%d, glass title %d, hr=0x%08lx)",
                 have ? "known" : "unknown", m.cxLeftWidth, m.cxRightWidth, m.cyTopHeight, m.cyBottomHeight,
                 eff.cyTopHeight, g_glassTitle.load() ? 1 : 0, static_cast<unsigned long>(hrExt));
        LogOnce(HIT_WIN10_FRAME, buf);
    }

    // Windows 10 accents ignore pure black / pure white tints (ExplorerBlurMica clamps them too).
    if (win10 && rgb == 0x000000u) rgb = 0x282828u;
    if (win10 && rgb == 0xFFFFFFu) rgb = 0xF9F9F9u;

    // Accent-based modes carry their tint in GradientColor; only the Windows 11 system
    // backdrops need us to paint the tint under the content ourselves.
    bool painterTints = false;
    const char* what = "?";
    bool wcaOk = true;
    DWORD wcaErr = 0;
    int flags = 2;
    auto setBackdrop = [&](DWORD v) {
        if (win11Backdrop) RealSetAttr(hwnd, kDwmwaSystemBackdropType, &v, sizeof(v));
    };
    auto setMica = [&](BOOL v) {
        if (win11 && !win11Backdrop) RealSetAttr(hwnd, kDwmwaMicaEffect, &v, sizeof(v));
    };
    auto win10Blur = [&]() {
        flags = alpha ? kAccentFlagsTint : kAccentFlagsWin10Extra;
        wcaOk = SetAccent(hwnd, ACCENT_ENABLE_BLURBEHIND, alpha ? ToAbgr(rgb, alpha) : 0, &wcaErr, flags);
    };

    if (c.lite) {
        setBackdrop(kDwmsbtNone);
        setMica(FALSE);
        wcaOk = SetAccent(hwnd, ACCENT_ENABLE_TRANSPARENTGRADIENT, ToAbgr(rgb, alpha), &wcaErr);
        what = "lite (transparent gradient)";
    } else {
        switch (c.mode) {
        case DANGER_MODE_BLUR:
            setBackdrop(kDwmsbtNone);
            setMica(FALSE);
            if (win10) win10Blur();
            else wcaOk = SetAccent(hwnd, ACCENT_ENABLE_BLURBEHIND, ToAbgr(rgb, alpha), &wcaErr);
            what = "blur accent";
            break;
        case DANGER_MODE_ACRYLIC:
            if (win11Backdrop) {
                SetAccent(hwnd, ACCENT_DISABLED, 0);
                setBackdrop(kDwmsbtTransient);
                painterTints = true;
                what = "acrylic backdrop (DWMSBT_TRANSIENTWINDOW)";
            } else {
                setMica(FALSE);
                if (alpha < kAcrylicMinAlpha) alpha = kAcrylicMinAlpha;  // tint 0% => faint, still acrylic
                if (win10) flags = kAccentFlagsTint | kAccentFlagsWin10Extra;
                wcaOk = SetAccent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, ToAbgr(rgb, alpha), &wcaErr, flags);
                what = "acrylic accent";
            }
            break;
        case DANGER_MODE_MICA:
        case DANGER_MODE_MICA_ALT:
        default:
            if (win11Backdrop) {
                SetAccent(hwnd, ACCENT_DISABLED, 0);
                setBackdrop(c.mode == DANGER_MODE_MICA_ALT ? kDwmsbtTabbed : kDwmsbtMainWindow);
                painterTints = true;
                what = "mica backdrop";
            } else if (win11) {
                SetAccent(hwnd, ACCENT_DISABLED, 0);
                setMica(TRUE);
                painterTints = true;
                what = "mica (attr 1029)";
            } else {
                win10Blur();  // Windows 10 fallback
                what = "blur accent (mica fallback on Windows 10)";
            }
            break;
        }
    }
    if (win10) UpdateAccentRect(hwnd, force);
    g_paintTint.store(painterTints && alpha ? ToPremulBgra(rgb, alpha) : 0u);
    // Live tint / strength / material changes only re-set the accent above; DWM redraws by itself.
    if (!repaint && !firstTime) return;
    Log("apply %p: %s, tint #%06lX alpha %lu, accent flags 0x%X, frame %s hr=0x%08lx, SetWindowCompositionAttribute=%s (err %lu), clear=%d glassText=%d dark=%d",
        static_cast<void*>(hwnd), what, static_cast<unsigned long>(rgb), static_cast<unsigned long>(alpha), flags,
        win11 ? "extend(-1)" : "not extended (Win10)", static_cast<unsigned long>(hrExt), wcaOk ? "ok" : "FAILED",
        static_cast<unsigned long>(wcaErr),
        g_clearBg.load() ? 1 : 0, g_glassText.load() ? 1 : 0, dark ? 1 : 0);
    RefreshChildren(hwnd, firstTime);
    Count(C_REDRAW);
    RedrawWindow(hwnd, nullptr, nullptr, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
}

void ApplyAll(bool repaint = true) {
    HWND list[kMaxWindows];
    const int n = SnapshotManaged(list, kMaxWindows);
    for (int i = 0; i < n; ++i) Apply(list[i], repaint);
}

// ---------------------------------------------------------------------------------------------
// Painting helpers
// ---------------------------------------------------------------------------------------------
SRWLOCK g_fillLock = SRWLOCK_INIT;
HDC g_fillDc = nullptr;
uint32_t* g_fillBits = nullptr;

// Fill rc with a premultiplied colour, replacing whatever is there (black => alpha 0 => glass).
bool AlphaFill(HDC hdc, const RECT* rc, uint32_t premul) {
    if (!o_FillRect) return false;
    o_FillRect(hdc, rc, static_cast<HBRUSH>(GetStockObject(BLACK_BRUSH)));
    if (!premul) return true;
    AcquireSRWLockExclusive(&g_fillLock);
    if (!g_fillDc) {
        HDC dc = CreateCompatibleDC(nullptr);
        if (dc) {
            BITMAPINFO bi{};
            bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
            bi.bmiHeader.biWidth = 1;
            bi.bmiHeader.biHeight = -1;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            void* bits = nullptr;
            HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, nullptr, 0);
            if (bmp && bits) {
                SelectObject(dc, bmp);
                g_fillDc = dc;
                g_fillBits = static_cast<uint32_t*>(bits);
            } else {
                if (bmp) DeleteObject(bmp);
                DeleteDC(dc);
            }
        }
    }
    if (g_fillDc && g_fillBits) {
        GdiFlush();
        *g_fillBits = premul;
        BLENDFUNCTION bf{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
        GdiAlphaBlend(hdc, rc->left, rc->top, rc->right - rc->left, rc->bottom - rc->top, g_fillDc, 0, 0, 1, 1, bf);
    }
    ReleaseSRWLockExclusive(&g_fillLock);
    return true;  // the clear itself succeeded even if the tint blend did not
}

// v0.6: what a cleared background becomes in the current paint: the toolbar band colour
// (opaque), the navigation-pane shade, or the usual tint (0 = fully clear glass).
uint32_t CurrentFill() {
    const int d = t_paint.depth;
    if (d > 0 && d <= 8) {
        if (t_paint.band[d - 1]) return ToPremulBgra(g_bandRgb.load(std::memory_order_relaxed), 255);
        if (t_paint.shade[d - 1]) {
            const uint32_t a = g_navShade.load(std::memory_order_relaxed);
            if (a) {
                LogOnce(HIT_NAV_SHADE, "navigation pane shade painted");
                return a << 24;  // premultiplied black
            }
        }
    }
    return g_paintTint.load(std::memory_order_relaxed);
}

// Fills rc with the current fill. In the band, the caption-button area stays clear so Windows'
// own minimize / maximize / close buttons (drawn by DWM under the client area) stay visible.
bool FillCurrent(HDC hdc, const RECT* rc) {
    // v0.9: always clear to seamless real glass (0) instead of painting an opaque solid stripe
    // over the ribbon/address row — looks unified and is faster on low-end CPUs.
    const uint32_t fill = 0;
    const int d = t_paint.depth;
    if (d > 0 && d <= 8 && t_paint.band[d - 1]) {
        const RECT cap = t_paint.cap[d - 1];
        RECT hit;
        if (cap.right > cap.left && IntersectRect(&hit, rc, &cap)) {
            bool ok = true;
            RECT parts[3] = {
                {rc->left, rc->top, hit.left, rc->bottom},     // left of the buttons
                {hit.left, hit.bottom, rc->right, rc->bottom}, // below the buttons
                {hit.right, rc->top, rc->right, hit.bottom},   // right of the buttons (rare)
            };
            for (const RECT& p : parts)
                if (p.right > p.left && p.bottom > p.top) ok = AlphaFill(hdc, &p, fill) && ok;
            AlphaFill(hdc, &hit, 0);  // clear: DWM's caption buttons show through
            LogOnce(HIT_CAPTION_GAP, "toolbar band: caption-button area left clear");
            return ok;
        }
        LogOnce(HIT_BAND_FILL, "toolbar band filled with the tint colour (Windows 10)");
    }
    return AlphaFill(hdc, rc, fill);
}

// ---------------------------------------------------------------------------------------------
// v0.6 rounded selection pills. An anti-aliased rounded rect is rendered into a small
// premultiplied scratch DIB and alpha-blended onto the target (keeps alpha on glass surfaces).
// ---------------------------------------------------------------------------------------------
thread_local HDC t_pillDc = nullptr;
thread_local HBITMAP t_pillBmp = nullptr;
thread_local uint32_t* t_pillBits = nullptr;
thread_local int t_pillW = 0, t_pillH = 0;

bool PillScratch(int w, int h) {
    if (w <= 0 || h <= 0 || w > 4096 || h > 512) return false;
    if (t_pillDc && t_pillW >= w && t_pillH >= h) return true;
    if (t_pillDc) {
        DeleteDC(t_pillDc);
        if (t_pillBmp) DeleteObject(t_pillBmp);
        t_pillDc = nullptr;
        t_pillBmp = nullptr;
        t_pillBits = nullptr;
    }
    const int nw = w < 256 ? 256 : w, nh = h < 48 ? 48 : h;
    HDC dc = CreateCompatibleDC(nullptr);
    if (!dc) return false;
    BITMAPINFO bi{};
    bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
    bi.bmiHeader.biWidth = nw;
    bi.bmiHeader.biHeight = -nh;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    void* bits = nullptr;
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, nullptr, 0);
    if (!bmp || !bits) {
        if (bmp) DeleteObject(bmp);
        DeleteDC(dc);
        return false;
    }
    SelectObject(dc, bmp);
    t_pillDc = dc;
    t_pillBmp = bmp;
    t_pillBits = static_cast<uint32_t*>(bits);
    t_pillW = nw;
    t_pillH = nh;
    return true;
}

// Coverage (0..1) of pixel (px, py) (centre at +0.5) in a w x h rounded rect of radius r.
inline float RRectCoverage(float px, float py, float w, float h, float r) {
    const float cx = px + 0.5f, cy = py + 0.5f;
    float dx = 0.f, dy = 0.f;
    if (cx < r) dx = r - cx; else if (cx > w - r) dx = cx - (w - r);
    if (cy < r) dy = r - cy; else if (cy > h - r) dy = cy - (h - r);
    float dist;
    if (dx > 0.f && dy > 0.f) {
        const float q = dx * dx + dy * dy;
        dist = q > 0.f ? std::sqrt(q) - r : -r;
    } else {
        const float ex = cx < w * 0.5f ? -cx : cx - w;   // distance outside left/right edge (negative inside)
        const float ey = cy < h * 0.5f ? -cy : cy - h;
        dist = ex > ey ? ex : ey;
    }
    float c = 0.5f - dist;
    return c < 0.f ? 0.f : (c > 1.f ? 1.f : c);
}

// fill/stroke: 0x00RRGGBB colours with alpha 0..255 each.
bool DrawPill(HDC hdc, const RECT* rc, int radius, uint32_t fillRgb, uint32_t fillA, uint32_t strokeRgb, uint32_t strokeA) {
    const int w = rc->right - rc->left, h = rc->bottom - rc->top;
    if (!PillScratch(w, h)) return false;
    GdiFlush();
    const float r = static_cast<float>(radius);
    const float fw = static_cast<float>(w), fh = static_cast<float>(h);
    const uint32_t fr = (fillRgb >> 16) & 0xFF, fg = (fillRgb >> 8) & 0xFF, fb = fillRgb & 0xFF;
    const uint32_t sr = (strokeRgb >> 16) & 0xFF, sg = (strokeRgb >> 8) & 0xFF, sb = strokeRgb & 0xFF;
    for (int y = 0; y < h; ++y) {
        uint32_t* row = t_pillBits + static_cast<size_t>(y) * t_pillW;
        for (int x = 0; x < w; ++x) {
            const float outer = RRectCoverage(static_cast<float>(x), static_cast<float>(y), fw, fh, r);
            if (outer <= 0.f) { row[x] = 0; continue; }
            const float inner = strokeA ? RRectCoverage(static_cast<float>(x) - 1.f, static_cast<float>(y) - 1.f, fw - 2.f, fh - 2.f, r > 1.f ? r - 1.f : 0.f) : outer;
            const float ring = outer - inner;  // the 1 px rim
            const float sheen = (y < h / 2) ? (1.f - static_cast<float>(y) / (fh * 0.5f)) * 22.f : 0.f;
            const float fa = inner * static_cast<float>(fillA) / 255.f;
            const float sa = ring * static_cast<float>(strokeA) / 255.f;
            const float a = fa + sa * (1.f - fa);
            const uint32_t A = static_cast<uint32_t>(a * 255.f + 0.5f);
            const float rr = (fr + sheen) > 255.f ? 255.f : (fr + sheen);
            const float gg = (fg + sheen) > 255.f ? 255.f : (fg + sheen);
            const float bb = (fb + sheen) > 255.f ? 255.f : (fb + sheen);
            const uint32_t R = static_cast<uint32_t>((rr * fa + sr * sa * (1.f - fa)) + 0.5f);
            const uint32_t G = static_cast<uint32_t>((gg * fa + sg * sa * (1.f - fa)) + 0.5f);
            const uint32_t B = static_cast<uint32_t>((bb * fa + sb * sa * (1.f - fa)) + 0.5f);
            row[x] = (A << 24) | ((R > A ? A : R) << 16) | ((G > A ? A : G) << 8) | (B > A ? A : B);
        }
    }
    BLENDFUNCTION bf{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
    return GdiAlphaBlend(hdc, rc->left, rc->top, w, h, t_pillDc, 0, 0, w, h, bf) != FALSE;
}

using GetDpiForWindow_t = UINT(WINAPI*)(HWND);
GetDpiForWindow_t g_GetDpiForWindow = nullptr;
int PaintDpi() {
    const int d = t_paint.depth;
    HWND h = (d > 0 && d <= 8) ? t_paint.hwnd[d - 1] : nullptr;
    if (h && g_GetDpiForWindow) {
        const UINT v = g_GetDpiForWindow(h);
        if (v >= 72 && v <= 480) return static_cast<int>(v);
    }
    return 96;
}

inline bool IsNeutral(COLORREF c) {
    const int r = GetRValue(c), g = GetGValue(c), b = GetBValue(c);
    const int mx = r > g ? (r > b ? r : b) : (g > b ? g : b);
    const int mn = r < g ? (r < b ? r : b) : (g < b ? g : b);
    return mx - mn <= 6;
}

// Explorer's plain background colours: dark greys in dark mode, whites in light mode.
// Selection and hover colours are tinted or lighter and are never matched.
bool IsBackgroundColor(COLORREF c) {
    if (c == CLR_INVALID) return false;
    c &= 0x00FFFFFF;
    if (!IsNeutral(c)) return false;
    const int v = GetGValue(c);
    if (g_dark.load(std::memory_order_relaxed)) return v <= 0x2C;
    return v >= 0xF0 || c == (GetSysColor(COLOR_WINDOW) & 0x00FFFFFF);
}

bool BrushColor(HBRUSH hbr, COLORREF* out) {
    if (!hbr) return false;
    const UINT_PTR v = reinterpret_cast<UINT_PTR>(hbr);
    if (v <= 31) {  // (HBRUSH)(COLOR_xxx + 1)
        *out = GetSysColor(static_cast<int>(v - 1));
        return true;
    }
    LOGBRUSH lb{};
    if (GetObjectW(hbr, sizeof(lb), &lb) != sizeof(lb) || lb.lbStyle != BS_SOLID) return false;
    *out = lb.lbColor;
    return true;
}

// Decide whether a solid fill of `color` over `rc` in the current paint should become glass.
bool ShouldClear(int kind, const RECT* rc, COLORREF color, bool colorKnown) {
    const int w = rc->right - rc->left, h = rc->bottom - rc->top;
    if (w <= 0 || h <= 0) return false;
    switch (kind) {
    case PK_CONTAINER:
        // v1.1: clear harsh 1-2 px grey divider/border lines too for a clean, line-free glass Explorer
        return w > 0 && h > 0;
    case PK_CONTENT:
    case PK_ADDRESS:
        return colorKnown && IsBackgroundColor(color);
    case PK_RIBBON: {
        if (!colorKnown || !IsNeutral(color)) return false;
        const int cw = t_paint.width[t_paint.depth - 1];
        return cw > 0 && w * 2 >= cw;  // full-width ribbon/title/tab rows, not buttons
    }
    default:
        return false;
    }
}

void LogClear(int kind, uint32_t contentBit, uint32_t containerBit, uint32_t ribbonBit, const char* api) {
    char buf[96];
    const char* k = kind == PK_CONTENT ? "content" : kind == PK_CONTAINER ? "container" : kind == PK_ADDRESS ? "address/search" : "ribbon";
    snprintf(buf, sizeof(buf), "cleared %s background via %s", k, api);
    if (kind == PK_ADDRESS) { LogOnce(HIT_ADDRESS, buf); return; }
    LogOnce(kind == PK_CONTENT ? contentBit : kind == PK_CONTAINER ? containerBit : ribbonBit, buf);
}

// Diagnostics (once): what kind of surface DirectUI/tree content is cleared into. A memory DC with
// a 32bpp bitmap keeps alpha 0 through its BitBlt to the window; anything else would not.
void LogDcKind(HDC hdc) {
    const DWORD type = GetObjectType(hdc);
    int bpp = 0;
    bool dib = false;
    if (type == OBJ_MEMDC) {
        HGDIOBJ bmp = GetCurrentObject(hdc, OBJ_BITMAP);
        DIBSECTION ds{};
        const int n = bmp ? GetObjectW(bmp, sizeof(ds), &ds) : 0;
        if (n >= static_cast<int>(sizeof(BITMAP))) bpp = ds.dsBm.bmBitsPixel;
        dib = n == static_cast<int>(sizeof(ds));
    } else {
        bpp = GetDeviceCaps(hdc, BITSPIXEL);
    }
    char buf[128];
    snprintf(buf, sizeof(buf), "content cleared into %s, %d bpp%s", type == OBJ_MEMDC ? "memory DC (offscreen buffer)"
             : type == OBJ_DC ? "window DC" : "other DC", bpp, type == OBJ_MEMDC ? (dib ? " DIB" : " DDB") : "");
    LogOnce(HIT_CONTENT_DC, buf);
}

bool DcIs32bppDib(HDC hdc) {
    HGDIOBJ bmp = GetCurrentObject(hdc, OBJ_BITMAP);
    if (!bmp) return false;
    DIBSECTION ds{};
    if (GetObjectW(bmp, sizeof(ds), &ds) != sizeof(ds)) return false;
    return ds.dsBm.bmBitsPixel == 32 && ds.dsBm.bmBits != nullptr;
}

HTHEME TextTheme() {
    HTHEME t = g_textTheme.load();
    if (!t) {
        t = OpenThemeData(nullptr, L"TEXTSTYLE");
        HTHEME expected = nullptr;
        if (t && !g_textTheme.compare_exchange_strong(expected, t)) {
            CloseThemeData(t);
            t = expected;
        }
    }
    return t;
}

// Draws text into a zeroed 32bpp buffer with DTT_COMPOSITED (correct per-pixel alpha), then
// alpha-blends it onto hdc. Returns false if anything is unusual; the caller then draws normally.
bool GlassText(HDC hdc, HTHEME theme, int part, int state, LPCWSTR text, int cch, DWORD fmt,
               const RECT* prc, const DTTOPTS* srcOpts, bool forceDcColor) {
    if (!hdc || !text || !prc || !theme || !o_DrawThemeTextEx || !o_DrawTextExW) return false;
    if (fmt & (DT_CALCRECT | DT_MODIFYSTRING | DT_TABSTOP)) return false;
    if (GetMapMode(hdc) != MM_TEXT || GetGraphicsMode(hdc) != GM_COMPATIBLE) return false;
    if (GetLayout(hdc) & LAYOUT_RTL) return false;

    RECT rc = *prc;
    if (rc.right <= rc.left || rc.bottom <= rc.top) return false;
    RECT area = rc;
    if (fmt & DT_NOCLIP) {
        RECT calc = rc;
        if (o_DrawTextExW(hdc, const_cast<LPWSTR>(text), cch, &calc, (fmt | DT_CALCRECT) & ~DT_MODIFYSTRING, nullptr))
            UnionRect(&area, &area, &calc);
    }
    RECT clip;
    const int ck = GetClipBox(hdc, &clip);
    if (ck == ERROR) return false;
    if (ck == NULLREGION || !IntersectRect(&area, &area, &clip)) return true;  // nothing visible
    if (area.right - area.left > 8192 || area.bottom - area.top > 8192) return false;

    if (!t_paint.bpInit) {
        t_paint.bpInit = 1;
        BufferedPaintInit();
    }
    DTTOPTS o{};
    if (srcOpts && srcOpts->dwSize >= offsetof(DTTOPTS, crText)) {
        std::memcpy(&o, srcOpts, srcOpts->dwSize < sizeof(o) ? srcOpts->dwSize : sizeof(o));
    }
    o.dwSize = sizeof(o);
    o.dwFlags |= DTT_COMPOSITED;
    o.dwFlags &= ~DTT_CALCRECT;
    if (forceDcColor) {
        o.dwFlags |= DTT_TEXTCOLOR;
        o.crText = GetTextColor(hdc);
    }

    // Readability: a soft 1 px shadow (dark under light text, light under dark text), blended at
    // ~43% so it lifts text off bright wallpapers without looking like an outline.
    Count(C_TEXT);
    const uint32_t shadowA = g_shadowAlpha.load(std::memory_order_relaxed);
    if (g_readability.load(std::memory_order_relaxed) && !g_offShadow.load(std::memory_order_relaxed) && shadowA > 2) {
        bool lightText = g_dark.load(std::memory_order_relaxed);
        if (o.dwFlags & DTT_TEXTCOLOR) {
            const COLORREF t = o.crText;
            lightText = (GetRValue(t) * 3 + GetGValue(t) * 6 + GetBValue(t)) / 10 >= 128;
        }
        RECT sa = area;
        OffsetRect(&sa, 1, 1);
        BLENDFUNCTION sbf{AC_SRC_OVER, 0, static_cast<BYTE>(shadowA > 255 ? 255 : shadowA), AC_SRC_ALPHA};
        BP_PAINTPARAMS sp{};
        sp.cbSize = sizeof(sp);
        sp.dwFlags = BPPF_ERASE;
        sp.pBlendFunction = &sbf;
        HDC smem = nullptr;
        HPAINTBUFFER spb = BeginBufferedPaint(hdc, &sa, BPBF_TOPDOWNDIB, &sp, &smem);
        if (spb && smem) {
            HGDIOBJ of = SelectObject(smem, GetCurrentObject(hdc, OBJ_FONT));
            SetBkMode(smem, TRANSPARENT);
            DTTOPTS so = o;
            so.dwFlags |= DTT_TEXTCOLOR;
            so.dwFlags &= ~(DTT_GLOWSIZE | DTT_SHADOWTYPE | DTT_SHADOWCOLOR | DTT_SHADOWOFFSET | DTT_BORDERSIZE | DTT_BORDERCOLOR);
            so.crText = lightText ? RGB(0, 0, 0) : RGB(255, 255, 255);
            RECT r2 = rc;
            OffsetRect(&r2, 1, 1);
            const HRESULT shr = o_DrawThemeTextEx(theme, smem, part, state, text, cch, fmt, &r2, &so);
            if (of) SelectObject(smem, of);
            EndBufferedPaint(spb, SUCCEEDED(shr) ? TRUE : FALSE);
            if (SUCCEEDED(shr)) LogOnce(HIT_SHADOW, "readability: text shadow drawn under glass text");
        } else if (spb) {
            EndBufferedPaint(spb, FALSE);
        }
    }

    BLENDFUNCTION bf{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
    BP_PAINTPARAMS pp{};
    pp.cbSize = sizeof(pp);
    pp.dwFlags = BPPF_ERASE;
    pp.pBlendFunction = &bf;
    HDC mem = nullptr;
    HPAINTBUFFER pb = BeginBufferedPaint(hdc, &area, BPBF_TOPDOWNDIB, &pp, &mem);
    if (!pb || !mem) return false;

    HGDIOBJ oldFont = SelectObject(mem, GetCurrentObject(hdc, OBJ_FONT));
    SetBkMode(mem, TRANSPARENT);
    RECT r = rc;
    const HRESULT hr = o_DrawThemeTextEx(theme, mem, part, state, text, cch, fmt, &r, &o);
    if (oldFont) SelectObject(mem, oldFont);
    EndBufferedPaint(pb, SUCCEEDED(hr) ? TRUE : FALSE);
    if (SUCCEEDED(hr)) LogOnce(HIT_GLASS_TEXT, "glass text (DrawThemeTextEx + DTT_COMPOSITED)");
    return SUCCEEDED(hr);
}

int TextHeight(HDC hdc, LPCWSTR text, int cch, const RECT* rc, UINT fmt) {
    RECT r = *rc;
    int h = o_DrawTextExW(hdc, const_cast<LPWSTR>(text), cch, &r, (fmt | DT_CALCRECT) & ~DT_MODIFYSTRING, nullptr);
    return h ? h : 1;
}

// ---------------------------------------------------------------------------------------------
// Theme classes (uxtheme ordinal 74 = GetThemeClass). Small cache, HTHEME -> kind.
// ---------------------------------------------------------------------------------------------
enum ThemeKind : unsigned char {
    TK_UNKNOWN = 0,
    TK_OTHER,
    TK_ITEMSVIEW,
    TK_NAVPANE,
    TK_STATUSBAR,
    TK_READINGPANE,
    TK_PROPERTREE,
    TK_HEADER,
    TK_REBAR,
    TK_PREVIEWPANE,
    TK_COMMANDMODULE,
    TK_CONTROLPANEL,
    TK_TREEVIEW,  // v0.6: navigation tree items (selection pills)
    TK_LISTVIEW,  // v0.6: classic list views (Control Panel, dialogs)
};
struct ThemeSlot {
    HTHEME h;
    unsigned char kind;
};
constexpr int kThemeSlots = 128;
ThemeSlot g_themeCache[kThemeSlots];
SRWLOCK g_themeLock = SRWLOCK_INIT;
int g_themeNext = 0;
int g_themeLogged = 0;

bool TokenIs(const wchar_t* s, const wchar_t* name) {
    // Accepts "Name", "DarkMode_Name", "App::Name", "DarkMode_Explorer::Name"; case-insensitive.
    const wchar_t* p = s;
    for (const wchar_t* q = s; *q; ++q)
        if (q[0] == L':' && q[1] == L':') p = q + 2;
    if (_wcsnicmp(p, L"DarkMode_", 9) == 0) p += 9;
    return _wcsicmp(p, name) == 0;
}

ThemeKind ThemeKindOf(HTHEME h) {
    if (!h || !g_GetThemeClass) return TK_UNKNOWN;
    AcquireSRWLockShared(&g_themeLock);
    for (int i = 0; i < kThemeSlots; ++i) {
        if (g_themeCache[i].h == h) {
            const ThemeKind k = static_cast<ThemeKind>(g_themeCache[i].kind);
            ReleaseSRWLockShared(&g_themeLock);
            return k;
        }
    }
    ReleaseSRWLockShared(&g_themeLock);

    wchar_t name[128] = {};
    if (FAILED(g_GetThemeClass(h, name, 128))) return TK_UNKNOWN;
    ThemeKind k = TK_OTHER;
    // The class may be a ';' separated list; check each token.
    wchar_t tok[128];
    for (const wchar_t* p = name; *p && k == TK_OTHER;) {
        int n = 0;
        while (*p && *p != L';' && n < 127) tok[n++] = *p++;
        tok[n] = 0;
        while (*p && *p != L';') ++p;
        if (*p == L';') ++p;
        if (TokenIs(tok, L"ItemsView")) k = TK_ITEMSVIEW;
        else if (TokenIs(tok, L"ExplorerNavPane")) k = TK_NAVPANE;
        else if (TokenIs(tok, L"ExplorerStatusBar")) k = TK_STATUSBAR;
        else if (TokenIs(tok, L"ReadingPane")) k = TK_READINGPANE;
        else if (TokenIs(tok, L"ProperTree")) k = TK_PROPERTREE;
        else if (TokenIs(tok, L"Header")) k = TK_HEADER;
        else if (TokenIs(tok, L"Rebar")) k = TK_REBAR;
        else if (TokenIs(tok, L"PreviewPane")) k = TK_PREVIEWPANE;
        else if (TokenIs(tok, L"CommandModule")) k = TK_COMMANDMODULE;
        else if (TokenIs(tok, L"ControlPanel")) k = TK_CONTROLPANEL;
        else if (TokenIs(tok, L"TreeView")) k = TK_TREEVIEW;
        else if (TokenIs(tok, L"ListView")) k = TK_LISTVIEW;
    }
    bool logIt = false;
    AcquireSRWLockExclusive(&g_themeLock);
    g_themeCache[g_themeNext].h = h;
    g_themeCache[g_themeNext].kind = k;
    g_themeNext = (g_themeNext + 1) % kThemeSlots;
    if (g_themeLogged < 48) { ++g_themeLogged; logIt = true; }
    ReleaseSRWLockExclusive(&g_themeLock);
    if (logIt) {
        char a[128];
        Narrow(name, a, 128);
        Log("theme class seen in folder-window thread: \"%s\" (kind %d)", a, static_cast<int>(k));
    }
    return k;
}

void ResetThemeCache() {
    AcquireSRWLockExclusive(&g_themeLock);
    for (auto& s : g_themeCache) s = ThemeSlot{};
    g_themeNext = 0;
    ReleaseSRWLockExclusive(&g_themeLock);
}

// ---------------------------------------------------------------------------------------------
// Navigation tree background (TVM_SETBKCOLOR). Original colours are kept to restore them.
// ---------------------------------------------------------------------------------------------
struct TreeSlot {
    HWND h;
    COLORREF orig;
    DWORD t0;    // v0.4.1: rate window start (GetTickCount)
    int n;       // TVM_SETBKCOLOR sent in that window
    bool giveUp; // Explorer keeps resetting it: stop fighting (each set repaints the tree)
};
TreeSlot g_trees[64];
SRWLOCK g_treeLock = SRWLOCK_INIT;
std::atomic<int> g_treesChanged{0};

// Called on the tree's own thread from inside its BeginPaint.
void FixTreeBackground(HWND tree, bool clear) {
    const COLORREF cur = static_cast<COLORREF>(SendMessageW(tree, kTvmGetBkColor, 0, 0));
    if (clear) {
        if (cur == RGB(0, 0, 0) || g_offTreeFix.load(std::memory_order_relaxed)) return;
        AcquireSRWLockExclusive(&g_treeLock);
        int slot = -1;
        bool giveUp = false, newlyGaveUp = false;
        for (int i = 0; i < 64; ++i) {
            if (g_trees[i].h == tree) { slot = i; break; }
            if (slot < 0 && (!g_trees[i].h || !IsWindow(g_trees[i].h))) slot = i;
        }
        if (slot >= 0) {
            TreeSlot& t = g_trees[slot];
            const DWORD now = GetTickCount();
            if (t.h != tree) {
                g_treesChanged.fetch_add(1);
                t = TreeSlot{tree, cur, now, 0, false};
            } else {
                // Keep the very first (Explorer's) colour as the original to restore.
                if (now - t.t0 > 5000) { t.t0 = now; t.n = 0; }
            }
            if (t.giveUp) giveUp = true;
            else if (++t.n > 6) { t.giveUp = giveUp = newlyGaveUp = true; }
        }
        ReleaseSRWLockExclusive(&g_treeLock);
        if (slot < 0) return;  // no room to remember the original: leave it alone
        if (giveUp) {
            if (newlyGaveUp) Log("backoff: navigation tree %p keeps resetting its background (set >6x in 5 s); leaving it alone",
                                 static_cast<void*>(tree));
            return;
        }
        Count(C_TREE_SET);
        SendMessageW(tree, kTvmSetBkColor, 0, static_cast<LPARAM>(RGB(0, 0, 0)));
        LogOnce(HIT_TREE_BK, "navigation tree background set to glass (TVM_SETBKCOLOR)");
    } else {
        COLORREF orig = CLR_INVALID;
        AcquireSRWLockExclusive(&g_treeLock);
        for (auto& t : g_trees) {
            if (t.h == tree) { orig = t.orig; t = TreeSlot{}; g_treesChanged.fetch_sub(1); break; }
        }
        ReleaseSRWLockExclusive(&g_treeLock);
        if (orig != CLR_INVALID) SendMessageW(tree, kTvmSetBkColor, 0, static_cast<LPARAM>(orig));
    }
}

bool TreeWasChanged(HWND tree) {
    bool found = false;
    AcquireSRWLockShared(&g_treeLock);
    for (auto& t : g_trees)
        if (t.h == tree) { found = true; break; }
    ReleaseSRWLockShared(&g_treeLock);
    return found;
}

// ---------------------------------------------------------------------------------------------
// Detours
// ---------------------------------------------------------------------------------------------
HWND WINAPI My_CreateWindowExW(DWORD ex, LPCWSTR cls, LPCWSTR name, DWORD style, int x, int y, int w, int h,
                               HWND parent, HMENU menu, HINSTANCE inst, LPVOID param) {
    HWND hwnd = o_CreateWindowExW(ex, cls, name, style, x, y, w, h, parent, menu, inst, param);
    if (hwnd && !parent && g_active.load(std::memory_order_relaxed) && IsCabinetClass(hwnd)) {
        bool isNew = false;
        if (AddManaged(hwnd, &isNew)) {
            if (isNew) Log("new folder window %p (CabinetWClass) on thread %lu", static_cast<void*>(hwnd),
                           static_cast<unsigned long>(GetCurrentThreadId()));
            Apply(hwnd);
        }
    }
    return hwnd;
}

// v0.6: the caption-button rectangle of `root`, in `hwnd`'s client coordinates (empty if none).
RECT CaptionGapIn(HWND hwnd, HWND root) {
    RECT out{0, 0, 0, 0};
    RECT b{}, wr{};
    if (!root || FAILED(DwmGetWindowAttribute(root, DWMWA_CAPTION_BUTTON_BOUNDS, &b, sizeof(b))) || !GetWindowRect(root, &wr))
        return out;
    if (b.right <= b.left || b.bottom <= b.top) return out;
    POINT p[2] = {{wr.left + b.left, wr.top + b.top}, {wr.left + b.right, wr.top + b.bottom}};
    if (!ScreenToClient(hwnd, &p[0]) || !ScreenToClient(hwnd, &p[1])) return out;
    if (p[1].y <= 0) return out;  // buttons are above this window
    out = RECT{p[0].x - 2, p[0].y < 0 ? 0 : p[0].y, p[1].x + 2, p[1].y};
    return out;
}

HDC WINAPI My_BeginPaint(HWND hwnd, LPPAINTSTRUCT ps) {
    const int d = t_paint.depth;
    unsigned char kind = PK_NONE;
    unsigned char band = 0, shade = 0;
    RECT cap{0, 0, 0, 0};
    int width = 0, height = 0;
    const bool clear = g_clearBg.load(std::memory_order_relaxed);
    // Cheap exits first: only threads that own a folder window are looked at.
    if (hwnd && (clear || g_treesChanged.load(std::memory_order_relaxed) > 0) && ThreadGate()) {
        Count(C_PAINT);
        // Windows 10: make sure the folder window clips its accent to the visible frame.
        if (g_UpdateAccentRect && g_active.load(std::memory_order_relaxed)) {
            HWND root = GetAncestor(hwnd, GA_ROOT);
            if (root && IsManaged(root)) EnsureAccentSubclass(root);
        }
        wchar_t cls[16];
        const bool isTree = GetClassNameW(hwnd, cls, 16) > 0 && wcscmp(cls, L"SysTreeView32") == 0;
        const PaintKind k = ClassifyPaintWindow(hwnd);  // PK_NONE for parts the user switched off
        if (isTree && (!clear || k == PK_NONE)) {
            if (TreeWasChanged(hwnd)) FixTreeBackground(hwnd, false);  // put the original back
        }
        if (k != PK_NONE && clear && IsManaged(GetAncestor(hwnd, GA_ROOT))) {
            if (isTree) FixTreeBackground(hwnd, true);
            kind = static_cast<unsigned char>(k);
            RECT rc;
            if (GetClientRect(hwnd, &rc)) {
                width = rc.right - rc.left;
                height = rc.bottom - rc.top;
            }
            // v0.6 look: toolbar band (Windows 10) and navigation-pane shade.
            if (IsWin10() && g_band.load(std::memory_order_relaxed) && InBandArea(hwnd)) {
                band = 1;
                if (k == PK_RIBBON) cap = CaptionGapIn(hwnd, GetAncestor(hwnd, GA_ROOT));
            } else if (g_navShade.load(std::memory_order_relaxed) && IsNavPaneWindow(hwnd)) {
                shade = 1;
            }
            LogOnce(k == PK_CONTENT ? HIT_PAINT_CONTENT : k == PK_CONTAINER ? HIT_PAINT_CONTAINER
                    : k == PK_ADDRESS ? HIT_ADDRESS : HIT_PAINT_RIBBON,
                    k == PK_CONTENT ? "paint of content window (DirectUI/tree) in a folder window"
                    : k == PK_CONTAINER ? "paint of container window in a folder window"
                    : k == PK_ADDRESS ? "paint of address/search box in a folder window"
                                      : "paint of ribbon (NetUIHWND) in a folder window");
        }
    }
    // Push BEFORE calling BeginPaint, so the WM_ERASEBKGND that BeginPaint sends is covered too.
    if (d < 8) {
        t_paint.hwnd[d] = hwnd;
        t_paint.kind[d] = kind;
        t_paint.width[d] = width;
        t_paint.height[d] = height;
        t_paint.band[d] = band;
        t_paint.shade[d] = shade;
        t_paint.cap[d] = cap;
    }
    t_paint.depth = d + 1;
    HDC hdc = o_BeginPaint(hwnd, ps);
    if (!hdc) t_paint.depth = d;  // nothing to pop later
    return hdc;
}

BOOL WINAPI My_EndPaint(HWND hwnd, const PAINTSTRUCT* ps) {
    const int d = t_paint.depth;
    if (d > 0) {
        // Pop only when it matches; tolerate unbalanced callers.
        if (d > 8 || t_paint.hwnd[d - 1] == hwnd) t_paint.depth = d - 1;
    }
    return o_EndPaint(hwnd, ps);
}

int WINAPI My_FillRect(HDC hdc, const RECT* rc, HBRUSH hbr) {
    const int kind = TopKind();
    if (kind != PK_NONE && hdc && rc) {
        COLORREF c = 0;
        const bool known = BrushColor(hbr, &c);
        // v0.9: restyle Windows 10's harsh solid accent `File` ribbon button into a sleek frosted glass pill
        if (kind == PK_RIBBON && known && !IsNeutral(c) && !t_paint.inPill) {
            const int w = rc->right - rc->left, h = rc->bottom - rc->top;
            if (rc->left <= 6 && w >= 36 && w <= 96 && h >= 18 && h <= 38) {
                AlphaFill(hdc, rc, 0);
                RECT pr{rc->left + 2, rc->top + 2, rc->right - 2, rc->bottom - 2};
                t_paint.inPill = 1;
                DrawPill(hdc, &pr, 6, g_accentRgb.load(std::memory_order_relaxed), 115, 0xFFFFFF, 75);
                t_paint.inPill = 0;
                return 1;
            }
        }
        if (ShouldClear(kind, rc, c, known) && FillCurrent(hdc, rc)) {
            if (kind == PK_CONTENT && !(g_hits.load(std::memory_order_relaxed) & HIT_CONTENT_DC)) LogDcKind(hdc);
            LogClear(kind, HIT_CLR_FILL_CONTENT, HIT_CLR_FILL_CONTAINER, HIT_CLR_FILL_RIBBON, "FillRect");
            return 1;
        }
    }
    return o_FillRect(hdc, rc, hbr);
}

BOOL WINAPI My_PatBlt(HDC hdc, int x, int y, int w, int h, DWORD rop) {
    const int kind = TopKind();
    if (kind != PK_NONE && hdc && rop == PATCOPY && w > 0 && h > 0) {
        COLORREF c = 0;
        const bool known = BrushColor(static_cast<HBRUSH>(GetCurrentObject(hdc, OBJ_BRUSH)), &c);
        RECT rc{x, y, x + w, y + h};
        if (ShouldClear(kind, &rc, c, known) && FillCurrent(hdc, &rc)) {
            LogOnce(HIT_CLR_PATBLT, "cleared background via PatBlt");
            return TRUE;
        }
    }
    return o_PatBlt(hdc, x, y, w, h, rop);
}

BOOL WINAPI My_ExtTextOutW(HDC hdc, int x, int y, UINT opt, const RECT* rc, LPCWSTR s, UINT c, const INT* dx) {
    const int kind = t_paint.inText ? PK_NONE : TopKind();
    if (kind == PK_NONE || !hdc) return o_ExtTextOutW(hdc, x, y, opt, rc, s, c, dx);

    UINT o = opt;
    // 1. Opaque background rectangle (also the classic "fast fill": ETO_OPAQUE with no text).
    if ((opt & ETO_OPAQUE) && rc && ShouldClear(kind, rc, GetBkColor(hdc), true) && FillCurrent(hdc, rc)) {
        LogOnce(HIT_CLR_ETO, "cleared background via ExtTextOutW(ETO_OPAQUE)");
        o &= ~static_cast<UINT>(ETO_OPAQUE);
        if (!s || c == 0) return TRUE;
    }
    if (!s || c == 0) return o_ExtTextOutW(hdc, x, y, o, rc, s, c, dx);

    // Text cells painted in the background colour (OPAQUE bk mode) would leave dark boxes.
    int oldBk = 0;
    if (GetBkMode(hdc) == OPAQUE && IsBackgroundColor(GetBkColor(hdc))) oldBk = SetBkMode(hdc, TRANSPARENT);

    BOOL ret = FALSE;
    bool done = false;
    // 2. Text on glass: redraw with correct alpha when the call is simple enough.
    if (c < 4096 && !dx && g_glassText.load(std::memory_order_relaxed) && GetBkMode(hdc) == TRANSPARENT &&
        !(o & (ETO_GLYPH_INDEX | ETO_PDY | ETO_RTLREADING | ETO_OPAQUE | ETO_IGNORELANGUAGE)) &&
        (GetTextAlign(hdc) & (TA_UPDATECP | TA_RIGHT | TA_CENTER | TA_BASELINE | TA_RTLREADING)) == 0 &&
        GetTextCharacterExtra(hdc) == 0) {
        SIZE sz{};
        if (GetTextExtentPoint32W(hdc, s, static_cast<int>(c), &sz) && sz.cx > 0 && sz.cy > 0) {
            RECT tr{x, y, x + sz.cx, y + sz.cy};
            bool clipOk = true, clipped = false;
            if ((o & ETO_CLIPPED) && rc) {
                clipOk = SaveDC(hdc) != 0;
                if (clipOk) {
                    IntersectClipRect(hdc, rc->left, rc->top, rc->right, rc->bottom);
                    clipped = true;
                }
            }
            if (clipOk) {
                t_paint.inText = 1;
                done = GlassText(hdc, TextTheme(), 0, 0, s, static_cast<int>(c),
                                 DT_SINGLELINE | DT_NOPREFIX | DT_LEFT | DT_TOP | DT_NOCLIP, &tr, nullptr, true);
                t_paint.inText = 0;
            }
            if (clipped) RestoreDC(hdc, -1);
            if (done) {
                ret = TRUE;
                LogOnce(HIT_GLASS_ETO, "glass text via ExtTextOutW");
            }
        }
    }
    if (!done) ret = o_ExtTextOutW(hdc, x, y, o, rc, s, c, dx);
    if (oldBk) SetBkMode(hdc, oldBk);
    return ret;
}

int WINAPI My_DrawTextW(HDC hdc, LPCWSTR text, int cch, LPRECT rc, UINT fmt) {
    if (!t_paint.inText && g_glassText.load(std::memory_order_relaxed) && Gated() && rc && text &&
        !(fmt & (DT_CALCRECT | DT_MODIFYSTRING))) {
        t_paint.inText = 1;
        const bool ok = GlassText(hdc, TextTheme(), 0, 0, text, cch, fmt, rc, nullptr, true);
        const int h = ok ? TextHeight(hdc, text, cch, rc, fmt) : 0;
        t_paint.inText = 0;
        if (ok) return h;
    }
    return o_DrawTextW(hdc, text, cch, rc, fmt);
}

int WINAPI My_DrawTextExW(HDC hdc, LPWSTR text, int cch, LPRECT rc, UINT fmt, LPDRAWTEXTPARAMS dtp) {
    if (!dtp && !t_paint.inText && g_glassText.load(std::memory_order_relaxed) && Gated() && rc && text &&
        !(fmt & (DT_CALCRECT | DT_MODIFYSTRING))) {
        t_paint.inText = 1;
        const bool ok = GlassText(hdc, TextTheme(), 0, 0, text, cch, fmt, rc, nullptr, true);
        const int h = ok ? TextHeight(hdc, text, cch, rc, fmt) : 0;
        t_paint.inText = 0;
        if (ok) return h;
    }
    return o_DrawTextExW(hdc, text, cch, rc, fmt, dtp);
}

HRESULT WINAPI My_DrawThemeText(HTHEME th, HDC hdc, int part, int state, LPCWSTR text, int cch, DWORD fmt,
                                DWORD fmt2, LPCRECT rc) {
    if (!t_paint.inText && th && g_glassText.load(std::memory_order_relaxed) && Gated() && rc && text) {
        t_paint.inText = 1;
        const bool ok = GlassText(hdc, th, part, state, text, cch, fmt, rc, nullptr, false);
        t_paint.inText = 0;
        if (ok) return S_OK;
    }
    return o_DrawThemeText(th, hdc, part, state, text, cch, fmt, fmt2, rc);
}

HRESULT WINAPI My_DrawThemeTextEx(HTHEME th, HDC hdc, int part, int state, LPCWSTR text, int cch, DWORD fmt,
                                  LPRECT rc, const DTTOPTS* opts) {
    if (!t_paint.inText && th && g_glassText.load(std::memory_order_relaxed) && Gated() && rc && text &&
        !(opts && (opts->dwFlags & (DTT_COMPOSITED | DTT_CALCRECT))) && !(fmt & DT_CALCRECT)) {
        t_paint.inText = 1;
        HRESULT hr = E_FAIL;
        if (DcIs32bppDib(hdc) && !g_readability.load(std::memory_order_relaxed)) {
            DTTOPTS o{};
            if (opts && opts->dwSize >= offsetof(DTTOPTS, crText))
                std::memcpy(&o, opts, opts->dwSize < sizeof(o) ? opts->dwSize : sizeof(o));
            o.dwSize = sizeof(o);
            o.dwFlags |= DTT_COMPOSITED;
            hr = o_DrawThemeTextEx(th, hdc, part, state, text, cch, fmt, rc, &o);
        } else if (GlassText(hdc, th, part, state, text, cch, fmt, rc, opts, false)) {
            hr = S_OK;
        }
        t_paint.inText = 0;
        if (SUCCEEDED(hr)) return hr;
    }
    return o_DrawThemeTextEx(th, hdc, part, state, text, cch, fmt, rc, opts);
}

// DirectUI reads its view backgrounds from the theme; black there means glass for us.
HRESULT WINAPI My_GetThemeColor(HTHEME th, int part, int state, int prop, COLORREF* color) {
    const HRESULT hr = o_GetThemeColor(th, part, state, prop, color);
    if (prop == kTmtFillColor && SUCCEEDED(hr) && color && g_clearBg.load(std::memory_order_relaxed) && ThreadGate()) {
        const ThemeKind k = ThemeKindOf(th);
        bool clear = false;
        switch (k) {
        case TK_ITEMSVIEW:
            clear = part == 0 && state == 0;
            break;
        case TK_NAVPANE:
            clear = part == 0 && state == 0 && PartOn(DANGER_PART_NAVPANE);
            break;
        case TK_STATUSBAR:
            clear = part == 0 && state == 0 && PartOn(DANGER_PART_STATUSBAR);
            break;
        case TK_READINGPANE: clear = part == 1 && state == 0; break;
        case TK_PROPERTREE: clear = part == 2 && state == 0; break;
        default: break;
        }
        if (clear) {
            *color = RGB(0, 0, 0);
            LogOnce(HIT_THEMECOLOR, "DirectUI view fill colour replaced (GetThemeColor TMT_FILLCOLOR)");
        }
    }
    return hr;
}

// v0.6: selection / hover rows (LVP_LISTITEM / TVP_TREEITEM = part 1) as rounded accent pills.
// States: 2 hot, 3 selected, 5 selected-not-focused, 6 hot-selected.
bool DrawSelectionPill(ThemeKind k, HDC hdc, int part, int state, LPCRECT rc) {
    if (!g_pills.load(std::memory_order_relaxed) || t_paint.inPill) return false;
    if (part != 1 || !(k == TK_ITEMSVIEW || k == TK_LISTVIEW || k == TK_TREEVIEW)) return false;
    if (state != 2 && state != 3 && state != 5 && state != 6) return false;
    const int w = rc->right - rc->left, h = rc->bottom - rc->top;
    if (w < 6 || h < 6 || h > 400) return false;
    const int dpi = PaintDpi();
    const int inset = k == TK_TREEVIEW ? (4 * dpi + 48) / 96 : (2 * dpi + 48) / 96;
    RECT r{rc->left + inset, rc->top + 1, rc->right - inset, rc->bottom - 1};
    if (r.right - r.left < 6) r = *rc;
    // Small rows (lists, tree) get capsule ends; tall tiles (icon view) a 7 px corner.
    const int rh = r.bottom - r.top;
    int radius = (7 * dpi + 48) / 96;
    if (rh <= (34 * dpi) / 96) radius = rh / 2 < (9 * dpi) / 96 ? rh / 2 : (9 * dpi) / 96;
    const bool dark = g_dark.load(std::memory_order_relaxed);
    const uint32_t acc = g_accentRgb.load(std::memory_order_relaxed);
    uint32_t fillRgb = acc, fillA = 0, strokeRgb = acc, strokeA = 0;
    switch (state) {
    case 2:  // hot
        fillRgb = dark ? 0xFFFFFFu : 0x000000u;
        fillA = dark ? 20 : 14;
        break;
    case 3:  // selected
        fillA = dark ? 84 : 64;
        strokeA = dark ? 150 : 120;
        break;
    case 6:  // hot + selected
        fillA = dark ? 104 : 80;
        strokeA = dark ? 170 : 130;
        break;
    default:  // 5: selected, window not focused
        fillRgb = dark ? 0xFFFFFFu : 0x000000u;
        fillA = dark ? 34 : 22;
        strokeRgb = fillRgb;
        strokeA = dark ? 30 : 20;
        break;
    }
    Count(C_PILL);
    t_paint.inPill = 1;
    const bool ok = DrawPill(hdc, &r, radius, fillRgb, fillA, strokeRgb, strokeA);
    t_paint.inPill = 0;
    if (ok) LogOnce(HIT_PILL, "selection drawn as a rounded accent pill");
    return ok;
}

// Returns true when the theme background part should not be drawn (it is made glass instead).
bool SkipThemeBackground(HTHEME th, HDC hdc, int part, int state, LPCRECT rc) {
    if (!th || !hdc || !rc || !ThreadGate()) return false;
    const bool clearOn = g_clearBg.load(std::memory_order_relaxed);
    if (!clearOn && !g_pills.load(std::memory_order_relaxed)) return false;
    const ThemeKind k = ThemeKindOf(th);
    if (DrawSelectionPill(k, hdc, part, state, rc)) return true;
    if (!clearOn) return false;
    bool skip = false, fill = false;
    switch (k) {
    case TK_REBAR:  // RP_BAND = 3, RP_BACKGROUND = 6
        skip = fill = (part == 3 || part == 6) && state == 0;
        break;
    case TK_HEADER:  // HP_HEADERITEM = 1: HIS_NORMAL = 1, HIS_SORTEDNORMAL = 4; part 0 = background
        skip = (part == 1 && (state == 1 || state == 4)) || (part == 0 && state == 1);
        break;
    case TK_PREVIEWPANE: skip = part == 1 && state == 1; break;
    case TK_COMMANDMODULE: skip = fill = part == 1 && state == 0; break;
    case TK_CONTROLPANEL: skip = fill = part == 2 && state == 0; break;
    default: break;
    }
    // Address and search boxes: their big background parts (the box itself) become glass with a
    // faint fill so the box stays visible. Small parts (buttons, arrows, hover states) are kept.
    if (!skip && InAddressPaint()) {
        const int d = t_paint.depth;
        const int cw = t_paint.width[d - 1], ch = t_paint.height[d - 1];
        const int w = rc->right - rc->left, h = rc->bottom - rc->top;
        if (cw > 0 && ch > 0 && w * 2 >= cw && h * 10 >= ch * 6 && w > 40) {
            const bool dark = g_dark.load(std::memory_order_relaxed);
            if (t_paint.band[d - 1] && !t_paint.inPill) {
                // v0.6 band: the box becomes a soft rounded field on the band colour
                FillCurrent(hdc, rc);
                const int dpi = PaintDpi();
                const int rad = h / 2 < (8 * dpi) / 96 ? h / 2 : (8 * dpi) / 96;
                t_paint.inPill = 1;
                DrawPill(hdc, rc, rad, dark ? 0xFFFFFFu : 0x000000u, dark ? 18 : 12, dark ? 0xFFFFFFu : 0x000000u, dark ? 24 : 18);
                t_paint.inPill = 0;
            } else {
                const uint32_t faint = dark ? ToPremulBgra(0xFFFFFF, 16) : ToPremulBgra(0x000000, 12);
                AlphaFill(hdc, rc, faint);
            }
            skip = true;
            if (!(g_hits.load(std::memory_order_relaxed) & HIT_ADDRESS_BG)) {
                char a[96];
                wchar_t name[96] = {};
                if (g_GetThemeClass) g_GetThemeClass(th, name, 96);
                Narrow(name, a, 96);
                char buf[200];
                snprintf(buf, sizeof(buf), "address/search box background made glass (theme \"%s\" part %d state %d, %dx%d)", a, part, state, w, h);
                LogOnce(HIT_ADDRESS_BG, buf);
            }
        }
    }
    if (fill) FillCurrent(hdc, rc);
    if (skip) LogOnce(HIT_THEMEBG, "theme background part made glass (Rebar/Header/...)");
    return skip;
}

HRESULT WINAPI My_DrawThemeBackground(HTHEME th, HDC hdc, int part, int state, LPCRECT rc, LPCRECT clip) {
    if (SkipThemeBackground(th, hdc, part, state, rc)) return S_OK;
    return o_DrawThemeBackground(th, hdc, part, state, rc, clip);
}

HRESULT WINAPI My_DrawThemeBackgroundEx(HTHEME th, HDC hdc, int part, int state, LPCRECT rc, const DTBGOPTS* opts) {
    if (SkipThemeBackground(th, hdc, part, state, rc)) return S_OK;
    return o_DrawThemeBackgroundEx(th, hdc, part, state, rc, opts);
}

// v0.6: the Windows 10 ribbon paints through buffered paint. Inside a band paint, a full-width
// buffer is pre-filled with the band colour, so areas the ribbon leaves untouched (the title
// strip) match instead of showing DWM's black frame. Our own buffers (text, pills) are skipped.
HPAINTBUFFER WINAPI My_BeginBufferedPaint(HDC target, const RECT* rc, BP_BUFFERFORMAT fmt, BP_PAINTPARAMS* pp, HDC* out) {
    HPAINTBUFFER pb = o_BeginBufferedPaint(target, rc, fmt, pp, out);
    const int d = t_paint.depth;
    if (pb && out && *out && rc && !t_paint.inText && !t_paint.inPill && d > 0 && d <= 8 && t_paint.band[d - 1] &&
        t_paint.kind[d - 1] == PK_RIBBON && g_band.load(std::memory_order_relaxed)) {
        const int w = rc->right - rc->left;
        const int cw = t_paint.width[d - 1];
        if (cw > 0 && w * 2 >= cw) {
            FillCurrent(*out, rc);
            LogOnce(HIT_BAND_PREFILL, "toolbar band: ribbon buffer pre-filled (BeginBufferedPaint)");
        }
    }
    return pb;
}

HRESULT WINAPI My_DwmExtendFrameIntoClientArea(HWND hwnd, const MARGINS* m) {
    if (hwnd && m && IsManaged(hwnd)) {
        Count(C_EXTEND_HOOK);
        WithEntry(hwnd, [&](WinEntry& e) { e.margins = *m; e.hasMargins = true; });
        // Windows 11: we own the frame (-1) while active. Windows 10: Explorer keeps its own
        // margins (its title strip); extending the client area there would paint it solid.
        if (g_active.load() && !IsWin10()) return S_OK;
        LogOnce(HIT_EXTEND_PASS, "Explorer's DwmExtendFrameIntoClientArea passed through (Windows 10)");
        if (g_active.load() && IsWin10()) {
            const MARGINS eff = EffectiveWin10Margins(hwnd, *m);
            WithEntry(hwnd, [&](WinEntry& e) { e.sent = eff; e.hasSent = true; });
            return o_DwmExtendFrameIntoClientArea(hwnd, &eff);
        }
    }
    return o_DwmExtendFrameIntoClientArea(hwnd, m);
}

HRESULT WINAPI My_DwmSetWindowAttribute(HWND hwnd, DWORD attr, LPCVOID pv, DWORD cb) {
    if (hwnd && pv && (attr == kDwmwaSystemBackdropType || attr == kDwmwaMicaEffect) && cb >= sizeof(DWORD) &&
        IsManaged(hwnd)) {
        const DWORD v = *static_cast<const DWORD*>(pv);
        WithEntry(hwnd, [&](WinEntry& e) {
            if (attr == kDwmwaSystemBackdropType) { e.backdrop = v; e.hasBackdrop = true; }
            else { e.mica = static_cast<BOOL>(v); e.hasMica = true; }
        });
        if (g_active.load()) return S_OK;
    }
    return o_DwmSetWindowAttribute(hwnd, attr, pv, cb);
}

// ---------------------------------------------------------------------------------------------
// Hook installation. Each hook is optional; a failed group disables the features that need it.
// ---------------------------------------------------------------------------------------------
template <class T>
bool HookApi(const wchar_t* module, const char* proc, void* detour, T* original) {
    HMODULE mod = GetModuleHandleW(module);
    if (!mod) mod = LoadLibraryW(module);
    if (!mod) { Log("hook %s: module not loaded", proc); return false; }
    void* target = reinterpret_cast<void*>(GetProcAddress(mod, proc));
    if (!target) { Log("hook %s: export not found", proc); return false; }
    void* tramp = nullptr;
    const MH_STATUS cs = MH_CreateHook(target, detour, &tramp);
    if (cs != MH_OK || !tramp) {  // *original stays the real API
        Log("hook %s: MH_CreateHook = %s", proc, MH_StatusToString(cs));
        return false;
    }
    // Publish the trampoline BEFORE the patch goes live: a detour entered right after
    // MH_EnableHook must never call the (now patched) real entry point and recurse.
    *original = reinterpret_cast<T>(tramp);
    MemoryBarrier();
    const MH_STATUS es = MH_EnableHook(target);
    if (es != MH_OK) {
        // Not patched: the trampoline still runs the original code, so *original stays valid.
        Log("hook %s: MH_EnableHook = %s", proc, MH_StatusToString(es));
        return false;
    }
    return true;
}

template <class T>
void ResolveReal(const wchar_t* module, const char* proc, T* original) {
    if (*original) return;
    HMODULE mod = GetModuleHandleW(module);
    if (!mod) mod = LoadLibraryW(module);
    if (mod) *original = reinterpret_cast<T>(reinterpret_cast<void*>(GetProcAddress(mod, proc)));
}

void InstallHooks() {
    ResolveReal(L"dwmapi.dll", "DwmExtendFrameIntoClientArea", &o_DwmExtendFrameIntoClientArea);
    ResolveReal(L"dwmapi.dll", "DwmSetWindowAttribute", &o_DwmSetWindowAttribute);
    const MH_STATUS init = MH_Initialize();
    if (init != MH_OK) {
        // No hooks at all: backdrop-only mode on windows found at load / reload time.
        Log("MH_Initialize = %s: running without hooks (frame effect only)", MH_StatusToString(init));
        return;
    }
    // Resolve every original first so a detour can never call a null pointer.
    ResolveReal(L"user32.dll", "CreateWindowExW", &o_CreateWindowExW);
    ResolveReal(L"user32.dll", "BeginPaint", &o_BeginPaint);
    ResolveReal(L"user32.dll", "EndPaint", &o_EndPaint);
    ResolveReal(L"user32.dll", "FillRect", &o_FillRect);
    ResolveReal(L"gdi32.dll", "PatBlt", &o_PatBlt);
    ResolveReal(L"gdi32.dll", "ExtTextOutW", &o_ExtTextOutW);
    ResolveReal(L"user32.dll", "DrawTextW", &o_DrawTextW);
    ResolveReal(L"user32.dll", "DrawTextExW", &o_DrawTextExW);
    ResolveReal(L"uxtheme.dll", "DrawThemeText", &o_DrawThemeText);
    ResolveReal(L"uxtheme.dll", "DrawThemeTextEx", &o_DrawThemeTextEx);
    ResolveReal(L"uxtheme.dll", "GetThemeColor", &o_GetThemeColor);
    ResolveReal(L"uxtheme.dll", "DrawThemeBackground", &o_DrawThemeBackground);
    ResolveReal(L"uxtheme.dll", "DrawThemeBackgroundEx", &o_DrawThemeBackgroundEx);
    ResolveReal(L"uxtheme.dll", "BeginBufferedPaint", &o_BeginBufferedPaint);
    if (HMODULE u = GetModuleHandleW(L"user32.dll"))
        g_GetDpiForWindow = reinterpret_cast<GetDpiForWindow_t>(reinterpret_cast<void*>(GetProcAddress(u, "GetDpiForWindow")));
    if (!o_CreateWindowExW || !o_BeginPaint || !o_EndPaint || !o_FillRect || !o_PatBlt || !o_ExtTextOutW ||
        !o_DrawTextW || !o_DrawTextExW || !o_DrawThemeText || !o_DrawThemeTextEx || !o_GetThemeColor ||
        !o_DrawThemeBackground || !o_DrawThemeBackgroundEx || !o_DwmExtendFrameIntoClientArea ||
        !o_DwmSetWindowAttribute) {
        Log("some APIs could not be resolved; running without hooks");
        return;
    }

    // The originals are swapped for trampolines one by one; until then the real API is used.
    bool dwmA = HookApi(L"dwmapi.dll", "DwmExtendFrameIntoClientArea",
                        reinterpret_cast<void*>(&My_DwmExtendFrameIntoClientArea), &o_DwmExtendFrameIntoClientArea);
    bool dwmB = HookApi(L"dwmapi.dll", "DwmSetWindowAttribute", reinterpret_cast<void*>(&My_DwmSetWindowAttribute),
                        &o_DwmSetWindowAttribute);
    bool cw = HookApi(L"user32.dll", "CreateWindowExW", reinterpret_cast<void*>(&My_CreateWindowExW), &o_CreateWindowExW);

    // Paint gate: BeginPaint/EndPaint must both succeed, then FillRect.
    // EndPaint is hooked before BeginPaint so a push can never happen without its pop.
    bool endOk = HookApi(L"user32.dll", "EndPaint", reinterpret_cast<void*>(&My_EndPaint), &o_EndPaint);
    bool beginOk = endOk && HookApi(L"user32.dll", "BeginPaint", reinterpret_cast<void*>(&My_BeginPaint), &o_BeginPaint);
    bool fillOk = beginOk && HookApi(L"user32.dll", "FillRect", reinterpret_cast<void*>(&My_FillRect), &o_FillRect);
    g_paintHooksOk = beginOk && fillOk;
    bool patOk = false, etoOk = false;
    if (g_paintHooksOk) {
        patOk = HookApi(L"gdi32.dll", "PatBlt", reinterpret_cast<void*>(&My_PatBlt), &o_PatBlt);
        etoOk = HookApi(L"gdi32.dll", "ExtTextOutW", reinterpret_cast<void*>(&My_ExtTextOutW), &o_ExtTextOutW);
    }

    // Theme-level backgrounds (DirectUI views, rebar, header) only need the thread gate.
    bool tc = HookApi(L"uxtheme.dll", "GetThemeColor", reinterpret_cast<void*>(&My_GetThemeColor), &o_GetThemeColor);
    bool tb = HookApi(L"uxtheme.dll", "DrawThemeBackground", reinterpret_cast<void*>(&My_DrawThemeBackground),
                      &o_DrawThemeBackground);
    bool tbx = HookApi(L"uxtheme.dll", "DrawThemeBackgroundEx", reinterpret_cast<void*>(&My_DrawThemeBackgroundEx),
                       &o_DrawThemeBackgroundEx);
    g_themeHooksOk = tc;
    // v0.6 band pre-fill (optional: without it the band still covers what the ribbon fills).
    bool bbp = false;
    if (g_paintHooksOk && o_BeginBufferedPaint)
        bbp = HookApi(L"uxtheme.dll", "BeginBufferedPaint", reinterpret_cast<void*>(&My_BeginBufferedPaint), &o_BeginBufferedPaint);

    bool a = false, b = false, c = false, d = false;
    if (g_paintHooksOk) {
        a = HookApi(L"user32.dll", "DrawTextW", reinterpret_cast<void*>(&My_DrawTextW), &o_DrawTextW);
        b = HookApi(L"user32.dll", "DrawTextExW", reinterpret_cast<void*>(&My_DrawTextExW), &o_DrawTextExW);
        c = HookApi(L"uxtheme.dll", "DrawThemeText", reinterpret_cast<void*>(&My_DrawThemeText), &o_DrawThemeText);
        d = HookApi(L"uxtheme.dll", "DrawThemeTextEx", reinterpret_cast<void*>(&My_DrawThemeTextEx), &o_DrawThemeTextEx);
        g_textHooksOk = a && b && c && d;
    }
    Log("hooks: DwmExtendFrame=%d DwmSetWindowAttribute=%d CreateWindowExW=%d BeginPaint=%d EndPaint=%d FillRect=%d "
        "PatBlt=%d ExtTextOutW=%d GetThemeColor=%d DrawThemeBackground=%d DrawThemeBackgroundEx=%d DrawTextW=%d "
        "DrawTextExW=%d DrawThemeText=%d DrawThemeTextEx=%d GetThemeClass(ord74)=%d BeginBufferedPaint=%d",
        dwmA, dwmB, cw, beginOk, endOk, fillOk, patOk, etoOk, tc, tb, tbx, a, b, c, d, g_GetThemeClass ? 1 : 0, bbp ? 1 : 0);
}

// ---------------------------------------------------------------------------------------------
// Worker thread
// ---------------------------------------------------------------------------------------------
// Returns true when the change needs Explorer to repaint (anything but tint/strength/material on Windows 10).
bool ReloadConfig() {
    DangerOSSharedConfig c{};
    const bool ok = ReadSharedConfig(&c);
    AcquireSRWLockExclusive(&g_cfgLock);
    const bool hadCfg = g_haveCfg;
    const DangerOSSharedConfig prev = g_cfg;
    g_haveCfg = ok;
    if (ok) g_cfg = c;
    ReleaseSRWLockExclusive(&g_cfgLock);

    bool big = true;
    if (ok && hadCfg) {
        big = prev.enabled != c.enabled || prev.clear_backgrounds != c.clear_backgrounds || prev.glass_text != c.glass_text ||
              prev.glass_titlebar != c.glass_titlebar || prev.parts_off != c.parts_off || prev.readability != c.readability ||
              prev.style_flags != c.style_flags || prev.band_rgb != c.band_rgb || prev.accent_rgb != c.accent_rgb ||
              prev.shadow_alpha != c.shadow_alpha || prev.nav_shade != c.nav_shade;
        // Windows 11 backdrops get their tint painted under the content, so a tint change repaints there.
        if (!IsWin10() && (prev.tint_rgb != c.tint_rgb || prev.opacity != c.opacity || prev.tint_auto != c.tint_auto ||
                           prev.mode != c.mode || prev.lite != c.lite))
            big = true;
    }

    const bool active = ok && c.enabled;
    const bool clear = active && c.clear_backgrounds && g_paintHooksOk && !g_offClear.load();
    g_active.store(active);
    g_clearBg.store(clear);
    g_glassText.store(clear && c.glass_text && g_textHooksOk);
    g_partsOff.store(ok ? c.parts_off : 0u);
    g_glassTitle.store(active && c.glass_titlebar && IsWin10());
    g_readability.store(ok && c.readability && g_glassText.load());
    g_band.store(clear && (c.style_flags & DANGER_STYLE_BAND) != 0 && IsWin10());
    g_pills.store(active && (c.style_flags & DANGER_STYLE_PILLS) != 0 && g_themeHooksOk);
    g_bandRgb.store(c.band_rgb & 0xFFFFFFu);
    g_accentRgb.store(c.accent_rgb ? (c.accent_rgb & 0xFFFFFFu) : 0x4C8DFFu);
    g_shadowAlpha.store(c.shadow_alpha ? (c.shadow_alpha > 255 ? 255u : c.shadow_alpha) : 110u);
    g_navShade.store(clear && PartOn(DANGER_PART_NAVPANE) ? (c.nav_shade > 200 ? 200u : c.nav_shade) : 0u);
    if (big) ResetThemeCache();
    if (!big) return false;
    if (ok)
        Log("config: enabled=%u mode=%u lite=%u tint_auto=%u tint=#%06X opacity=%u clear=%u glass_text=%u title=%u parts_off=0x%X readability=%u -> active=%d clear=%d glassText=%d",
            c.enabled, c.mode, c.lite, c.tint_auto, c.tint_rgb & 0xFFFFFFu, c.opacity, c.clear_backgrounds, c.glass_text,
            c.glass_titlebar, c.parts_off, c.readability, active ? 1 : 0, clear ? 1 : 0, g_glassText.load() ? 1 : 0);
    if (ok)
        Log("config v0.6: style_flags=0x%X band=#%06X (on=%d) pills=%d accent=#%06X shadow=%u navShade=%u",
            c.style_flags, c.band_rgb & 0xFFFFFFu, g_band.load() ? 1 : 0, g_pills.load() ? 1 : 0, c.accent_rgb & 0xFFFFFFu,
            g_shadowAlpha.load(), g_navShade.load());
    else
        Log("config: shared settings block not readable (is DangerOS.exe running?) -> inactive");
    return true;
}

BOOL CALLBACK EnumCabinet(HWND hwnd, LPARAM) {
    DWORD pid = 0;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid == GetCurrentProcessId() && IsCabinetClass(hwnd)) {
        bool isNew = false;
        if (AddManaged(hwnd, &isNew) && isNew) {
            wchar_t title[80] = {};
            GetWindowTextW(hwnd, title, 80);
            char t[80];
            Narrow(title, t, 80);
            Log("found folder window %p (CabinetWClass) \"%s\" visible=%d thread %lu", static_cast<void*>(hwnd), t,
                IsWindowVisible(hwnd) ? 1 : 0, static_cast<unsigned long>(GetWindowThreadProcessId(hwnd, nullptr)));
        }
    }
    return TRUE;
}

// ---------------------------------------------------------------------------------------------
// v0.4.1 watchdog (runs on the worker thread every ~10 s). Measures Explorer's CPU and Danger OS's
// per-feature counters. Logs (at most every 30 s) only when something is abnormal, and backs off
// the feature whose counter is running away when Explorer's CPU is above 15%.
// ---------------------------------------------------------------------------------------------
struct Watchdog {
    ULONGLONG t0 = 0;        // ms
    ULONGLONG cpu0 = 0;      // 100 ns units, kernel + user
    ULONGLONG lastLog = 0;
    uint32_t prev[C_COUNT] = {};
    int ncpu = 1;
    int hot = 0;             // consecutive hot ticks

    static ULONGLONG ProcCpu() {
        FILETIME c, e, k, u;
        if (!GetProcessTimes(GetCurrentProcess(), &c, &e, &k, &u)) return 0;
        return ((ULONGLONG)k.dwHighDateTime << 32 | k.dwLowDateTime) + ((ULONGLONG)u.dwHighDateTime << 32 | u.dwLowDateTime);
    }
    void Init() {
        SYSTEM_INFO si{};
        GetSystemInfo(&si);
        ncpu = si.dwNumberOfProcessors ? static_cast<int>(si.dwNumberOfProcessors) : 1;
        t0 = GetTickCount64();
        cpu0 = ProcCpu();
        for (int i = 0; i < C_COUNT; ++i) prev[i] = g_ctr[i].load(std::memory_order_relaxed);
    }
    void Tick() {
        const ULONGLONG now = GetTickCount64();
        const ULONGLONG dt = now - t0;
        if (dt < 9500) return;  // events in between do not reset the window
        const ULONGLONG cpu = ProcCpu();
        const double pct = (double)(cpu - cpu0) / 10000.0 / (double)dt / ncpu * 100.0;  // whole-machine %
        double rate[C_COUNT];
        for (int i = 0; i < C_COUNT; ++i) {
            const uint32_t v = g_ctr[i].load(std::memory_order_relaxed);
            rate[i] = (double)(v - prev[i]) * 1000.0 / (double)dt;
            prev[i] = v;
        }
        t0 = now;
        cpu0 = cpu;

        // What "abnormal" means for each path (per second, sustained over the 10 s window).
        const bool subStorm = rate[C_SUBCLASS] > 30 || rate[C_SUB_THROTTLED] > 1 || rate[C_ACCENT_RECT] > 30;
        const bool extStorm = rate[C_EXTEND] > 30 || rate[C_EXTEND_HOOK] > 30;
        const bool applyStorm = rate[C_APPLY] > 10 || rate[C_RELOAD] > 10 || rate[C_WCA] > 30;
        const bool treeStorm = rate[C_TREE_SET] > 1;
        const bool paintStorm = rate[C_PAINT] > 300;
        const bool textStorm = rate[C_TEXT] > 3000;
        const bool redrawStorm = rate[C_REDRAW] > 5;
        const bool pillStorm = rate[C_PILL] > 2000;
        const bool anyStorm = subStorm || extStorm || applyStorm || treeStorm || paintStorm || textStorm || redrawStorm || pillStorm;
        const bool cpuHot = pct > 15.0;
        hot = cpuHot ? hot + 1 : 0;

        if ((anyStorm || cpuHot) && now - lastLog >= 30000) {
            lastLog = now;
            char buf[900];
            int n = snprintf(buf, sizeof(buf), "watchdog: explorer cpu %.1f%% (machine, %d cpus) over %.1fs; per second:", pct,
                             ncpu, dt / 1000.0);
            for (int i = 0; i < C_COUNT && n > 0 && n < (int)sizeof(buf) - 40; ++i)
                if (rate[i] >= 0.05) n += snprintf(buf + n, sizeof(buf) - n, " %s=%.1f", kCtrName[i], rate[i]);
            if (n > 0 && n < (int)sizeof(buf) - 60)
                snprintf(buf + n, sizeof(buf) - n, "%s", anyStorm ? "  <- Danger OS hot path" : "  (Danger OS counters normal: not Danger OS)");
            Log("%s", buf);
        }
        if (!cpuHot || !anyStorm) return;

        // Back off the offending feature(s). Each one only once; all logged.
        if ((subStorm || extStorm) && !g_offSubclass.exchange(true))
            Log("backoff: accent subclass / margin re-assert disabled (WINDOWPOSCHANGED %.1f/s, accentRect %.1f/s, extend %.1f/s)",
                rate[C_SUBCLASS], rate[C_ACCENT_RECT], rate[C_EXTEND]);
        if (applyStorm && g_applyGapMs.load() < 500) {
            g_applyGapMs.store(500);
            Log("backoff: settings applies limited to 2/s (apply %.1f/s, reload %.1f/s)", rate[C_APPLY], rate[C_RELOAD]);
        }
        if (pillStorm && g_pills.exchange(false))
            Log("backoff: rounded selection pills disabled in this Explorer (pill %.1f/s)", rate[C_PILL]);
        if (treeStorm && !g_offTreeFix.exchange(true))
            Log("backoff: navigation tree background fix disabled (TVM_SETBKCOLOR %.1f/s)", rate[C_TREE_SET]);
        if ((paintStorm || textStorm) && !g_offShadow.exchange(true)) {
            Log("backoff: readability text shadow disabled (folderPaint %.1f/s, glassText %.1f/s)", rate[C_PAINT], rate[C_TEXT]);
        } else if ((paintStorm || textStorm || redrawStorm) && hot >= 2 && !g_offClear.exchange(true)) {
            // Second hot window in a row with paint still running away: stop clearing backgrounds.
            g_clearBg.store(false);
            g_glassText.store(false);
            g_readability.store(false);
            Log("backoff: see-through backgrounds disabled in this Explorer (folderPaint %.1f/s, redraw %.1f/s); "
                "restart Explorer to try again", rate[C_PAINT], rate[C_REDRAW]);
        }
    }
};

DWORD WINAPI Worker(LPVOID) {
    wchar_t name[64];
    const DWORD pid = GetCurrentProcessId();
    InitLogPath();

    // Created first: its existence tells the daemon "already loaded here", even in safe mode.
    swprintf(name, 64, DANGER_RELOAD_EVENT_FMT, static_cast<unsigned long>(pid));
    HANDLE reload = CreateEventW(nullptr, FALSE, FALSE, name);
    // v0.4 marker: lets DangerOS.exe tell an up-to-date engine from an older one still loaded here.
    swprintf(name, 64, DANGER_ENGINE4_EVENT_FMT, static_cast<unsigned long>(pid));
    HANDLE marker = CreateEventW(nullptr, TRUE, FALSE, name);
    (void)marker;  // kept for the life of the process
    // v0.6 marker: the engine understands the v0.6 look (band, pills, shade).
    swprintf(name, 64, DANGER_ENGINE6_EVENT_FMT, static_cast<unsigned long>(pid));
    HANDLE marker6 = CreateEventW(nullptr, TRUE, FALSE, name);
    (void)marker6;

    auto signalLoaded = [&]() {
        wchar_t n2[64];
        swprintf(n2, 64, DANGER_LOADED_EVENT_FMT, static_cast<unsigned long>(pid));
        HANDLE ev = OpenEventW(EVENT_MODIFY_STATE, FALSE, n2);
        if (ev) { SetEvent(ev); CloseHandle(ev); }
    };

    // Safe mode: hold Esc while Danger OS injects (or while Explorer starts) and the DLL stays inert.
    const bool safeMode = (GetAsyncKeyState(VK_ESCAPE) & 0x8000) != 0;
    DWORD ubr = 0;
    g_build = GetBuild(&ubr);
    const bool supported = g_build >= 19041;  // Windows 10 20H1+ (22H2 = 19045) and Windows 11
    {
        wchar_t modPath[MAX_PATH] = {};
        GetModuleFileNameW(g_module, modPath, MAX_PATH);
        char mp[MAX_PATH], cl[200];
        Narrow(modPath, mp, MAX_PATH);
        Narrow(GetCommandLineW(), cl, 200);
        Log("danger_glass v0.6 loaded into explorer.exe pid %lu (cmdline: %s), Windows build %lu.%lu, dll %s, safeMode=%d",
            static_cast<unsigned long>(pid), cl, static_cast<unsigned long>(g_build), static_cast<unsigned long>(ubr), mp,
            safeMode ? 1 : 0);
    }
    if (!reload || safeMode || !supported) {
        Log("staying inert (%s)", !reload ? "reload event could not be created" : safeMode ? "Esc held: safe mode"
                                                                                           : "unsupported Windows build");
        signalLoaded();
        return 0;  // inert forever; reload event (if any) is intentionally kept alive
    }

    HMODULE user32 = GetModuleHandleW(L"user32.dll");
    if (user32)
        g_SetWCA = reinterpret_cast<SetWindowCompositionAttribute_t>(
            reinterpret_cast<void*>(GetProcAddress(user32, "SetWindowCompositionAttribute")));
    HMODULE ux = GetModuleHandleW(L"uxtheme.dll");
    if (!ux) ux = LoadLibraryW(L"uxtheme.dll");
    if (ux)
        g_GetThemeClass = reinterpret_cast<GetThemeClass_t>(reinterpret_cast<void*>(GetProcAddress(ux, MAKEINTRESOURCEA(74))));
    if (!g_SetWCA) Log("SetWindowCompositionAttribute not found in user32");
    if (g_build < 22000) {  // Windows 10 only: dwmapi #159 is DwmUpdateAccentBlurRect there
        HMODULE dwm = GetModuleHandleW(L"dwmapi.dll");
        if (!dwm) dwm = LoadLibraryW(L"dwmapi.dll");
        if (dwm)
            g_UpdateAccentRect = reinterpret_cast<DwmUpdateAccentBlurRect_t>(
                reinterpret_cast<void*>(GetProcAddress(dwm, MAKEINTRESOURCEA(159))));
        HMODULE cc = GetModuleHandleW(L"comctl32.dll");
        if (!cc) cc = LoadLibraryW(L"comctl32.dll");
        if (cc) {
            g_SetWindowSubclass = reinterpret_cast<SetWindowSubclass_t>(reinterpret_cast<void*>(GetProcAddress(cc, "SetWindowSubclass")));
            g_DefSubclassProc = reinterpret_cast<DefSubclassProc_t>(reinterpret_cast<void*>(GetProcAddress(cc, "DefSubclassProc")));
            g_RemoveWindowSubclass = reinterpret_cast<RemoveWindowSubclass_t>(reinterpret_cast<void*>(GetProcAddress(cc, "RemoveWindowSubclass")));
            if (!g_SetWindowSubclass) g_SetWindowSubclass = reinterpret_cast<SetWindowSubclass_t>(reinterpret_cast<void*>(GetProcAddress(cc, MAKEINTRESOURCEA(410))));
            if (!g_RemoveWindowSubclass) g_RemoveWindowSubclass = reinterpret_cast<RemoveWindowSubclass_t>(reinterpret_cast<void*>(GetProcAddress(cc, MAKEINTRESOURCEA(412))));
            if (!g_DefSubclassProc) g_DefSubclassProc = reinterpret_cast<DefSubclassProc_t>(reinterpret_cast<void*>(GetProcAddress(cc, MAKEINTRESOURCEA(413))));
        }
        Log("Windows 10 path: frame not extended into client; DwmUpdateAccentBlurRect(#159)=%d SetWindowSubclass=%d",
            g_UpdateAccentRect ? 1 : 0, (g_SetWindowSubclass && g_DefSubclassProc) ? 1 : 0);
    }
    g_dark.store(ReadDarkMode());

    InstallHooks();
    ReloadConfig();
    EnumWindows(EnumCabinet, 0);
    ApplyAll();
    signalLoaded();

    // Theme changes (light/dark) come from the registry: event-driven, no polling.
    HKEY personalize = nullptr;
    HANDLE themeEv = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", 0,
                      KEY_NOTIFY | KEY_QUERY_VALUE, &personalize) != ERROR_SUCCESS)
        personalize = nullptr;
    auto armTheme = [&]() {
        if (personalize && themeEv)
            RegNotifyChangeKeyValue(personalize, FALSE, REG_NOTIFY_CHANGE_LAST_SET, themeEv, TRUE);
    };
    armTheme();

    Watchdog wd;
    wd.Init();
    ULONGLONG lastApply = 0;
    for (;;) {
        HANDLE hs[2] = {reload, themeEv};
        const DWORD count = (personalize && themeEv) ? 2 : 1;
        // 10 s timeout = the watchdog tick (one cheap wake-up every 10 s, nothing else polls).
        const DWORD r = WaitForMultipleObjects(count, hs, FALSE, 10000);
        wd.Tick();
        if (r == WAIT_TIMEOUT) continue;
        if (r == WAIT_OBJECT_0) {
            Count(C_RELOAD);
            // Coalesce bursts (live slider = one event per 50 ms): at most one apply per gap; the
            // auto-reset event folds everything signalled meanwhile into this one pass.
            const DWORD gap = g_applyGapMs.load();
            const ULONGLONG now = GetTickCount64();
            if (lastApply && now - lastApply < gap) Sleep(static_cast<DWORD>(gap - (now - lastApply)));
            lastApply = GetTickCount64();
            const bool big = ReloadConfig();
            EnumWindows(EnumCabinet, 0);  // pick up windows opened while we were disabled
            ApplyAll(big);
        } else if (r == WAIT_OBJECT_0 + 1) {
            armTheme();
            const bool dark = ReadDarkMode();
            if (dark != g_dark.load()) {
                g_dark.store(dark);
                Log("theme changed: dark=%d", dark ? 1 : 0);
                HTHEME old = g_textTheme.exchange(nullptr);
                (void)old;  // leaked on purpose: another thread may still be drawing with it
                ResetThemeCache();
                ApplyAll();
            }
        } else {
            Sleep(1000);  // should never happen; avoid a hot loop if the handles go bad
        }
    }
}

bool HostIsExplorer() {
    wchar_t path[MAX_PATH];
    const DWORD n = GetModuleFileNameW(nullptr, path, MAX_PATH);
    if (n == 0 || n >= MAX_PATH) return false;
    const wchar_t* base = wcsrchr(path, L'\\');
    base = base ? base + 1 : path;
    return _wcsicmp(base, L"explorer.exe") == 0;
}

}  // namespace

// Exported only so DangerOS.exe can load the DLL into Explorer with SetWindowsHookEx(WH_GETMESSAGE).
extern "C" __declspec(dllexport) LRESULT CALLBACK DangerOSGetMsgProc(int code, WPARAM wParam, LPARAM lParam) {
    return CallNextHookEx(nullptr, code, wParam, lParam);
}

BOOL APIENTRY DllMain(HMODULE module, DWORD reason, LPVOID) {
    if (reason != DLL_PROCESS_ATTACH) return TRUE;
    DisableThreadLibraryCalls(module);
    g_module = module;
    if (!HostIsExplorer()) return TRUE;  // inert in DangerOS.exe and anywhere else
    bool expected = false;
    if (!g_started.compare_exchange_strong(expected, true)) return TRUE;
    // Pin: the module must outlive any thread that may be inside a detour.
    HMODULE pinned = nullptr;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                            reinterpret_cast<LPCWSTR>(&DangerOSGetMsgProc), &pinned))
        return TRUE;  // cannot pin -> stay inert (unload could otherwise leave dangling hooks)
    HANDLE t = CreateThread(nullptr, 256 * 1024, Worker, nullptr, STACK_SIZE_PARAM_IS_A_RESERVATION, nullptr);
    if (t) {
        SetThreadPriority(t, THREAD_PRIORITY_BELOW_NORMAL);
        CloseHandle(t);
    }
    return TRUE;
}
