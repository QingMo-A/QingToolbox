#pragma once
#include <windows.h>
#include <commctrl.h>
#include <dwmapi.h>
#include <stdlib.h>
#include <SDL3/SDL.h>

// The host accepts only 16 profile codes, never command-line text.
int qt_quality_exit;
static int qt_profile;
static SDL_Window *qt_wait;
static char *qt_title;
#define QT_RAISE_TIMER 819
static BOOL qt_temporary_top;
static const UINT qt_pos_flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
static void qt_present(SDL_Window *window) {
    HWND hwnd = SDL_GetPointerProperty(SDL_GetWindowProperties(window),
                                      SDL_PROP_WINDOW_WIN32_HWND_POINTER, NULL);
    if (!hwnd || IsIconic(hwnd) || !IsWindowVisible(hwnd)) return;
    BOOL pinned = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST) != 0;
    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, qt_pos_flags);
    BOOL focused = SetForegroundWindow(hwnd);
    // Windows may deny focus after the user switches apps during startup.
    // Keep the new picture visible briefly, without repeatedly taking focus.
    if (!pinned) {
        qt_temporary_top = !focused && SetTimer(hwnd, QT_RAISE_TIMER, 1400, NULL) != 0;
        if (!qt_temporary_top)
            SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, qt_pos_flags);
    }
}
static const COLORREF qt_dark = RGB(20, 29, 46);
static void qt_frame(HWND hwnd) {
    DWORD rounded = 2, dark = 1;
    COLORREF edge = RGB(75, 122, 184), ink = RGB(233, 243, 255);
    DwmSetWindowAttribute(hwnd, 20, &dark, sizeof dark);
    DwmSetWindowAttribute(hwnd, 33, &rounded, sizeof rounded);
    DwmSetWindowAttribute(hwnd, 34, &edge, sizeof edge);
    DwmSetWindowAttribute(hwnd, 35, &qt_dark, sizeof qt_dark);
    DwmSetWindowAttribute(hwnd, 36, &ink, sizeof ink);
}

void qt_wait_end(void) {
    if (qt_wait) {
        SDL_DestroyWindow(qt_wait);
        qt_wait = NULL;
    }
}

static LRESULT CALLBACK qt_wait_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp,
                                     UINT_PTR id, DWORD_PTR ref) {
    if (msg == WM_CLOSE) {
        SDL_Event quit = { .type = SDL_EVENT_QUIT };
        SDL_PushEvent(&quit);
        return 0;
    }
    if (msg == WM_NCDESTROY) RemoveWindowSubclass(hwnd, qt_wait_proc, id);
    return DefSubclassProc(hwnd, msg, wp, lp);
}

void qt_wait_begin(void) {
    qt_wait = SDL_CreateWindow("QingToolbox  ·  正在准备手机画面", 340, 90,
                               SDL_WINDOW_HIDDEN | SDL_WINDOW_UTILITY);
    if (!qt_wait) return;
    HWND hwnd = SDL_GetPointerProperty(SDL_GetWindowProperties(qt_wait),
                                      SDL_PROP_WINDOW_WIN32_HWND_POINTER, NULL);
    if (!hwnd) { qt_wait_end(); return; }
    SetWindowSubclass(hwnd, qt_wait_proc, 818, 0);
    qt_frame(hwnd);
    SDL_Surface *s = SDL_GetWindowSurface(qt_wait);
    if (!s) { qt_wait_end(); return; }
    SDL_FillSurfaceRect(s, NULL, SDL_MapSurfaceRGB(s, 20,29,46));
    for (int i=0; i<5; ++i) {
        int h = 10 + (2-abs(i-2))*10;
        SDL_Rect bar = {s->w/2-26+i*12, (s->h-h)/2, 5, h};
        SDL_FillSurfaceRect(s, &bar, SDL_MapSurfaceRGB(s, 104, 210, 254));
    }
    SDL_ShowWindow(qt_wait);
    SDL_UpdateWindowSurface(qt_wait);
}

static const wchar_t *qt_sizes[] = {L"1280 px", L"1920 px", L"2560 px", L"原生"};
static const wchar_t *qt_rates[] = {L"30 FPS", L"60 FPS", L"90 FPS", L"120 FPS"};

static LRESULT CALLBACK
qt_quality_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp, UINT_PTR id, DWORD_PTR ref) {
    if (msg == WM_TIMER && wp == QT_RAISE_TIMER && qt_temporary_top) {
        qt_temporary_top = FALSE;
        KillTimer(hwnd, QT_RAISE_TIMER);
        SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, qt_pos_flags);
        return 0;
    }
    if (msg == WM_MEASUREITEM && !wp) {
        MEASUREITEMSTRUCT *m = (MEASUREITEMSTRUCT *)lp;
        if (m->CtlType == ODT_MENU && (m->itemData == 1 || m->itemData == 2)) {
            m->itemWidth = MulDiv(116, GetDpiForWindow(hwnd), 96);
            m->itemHeight = MulDiv(32, GetDpiForWindow(hwnd), 96);
            return TRUE;
        }
    }
    if (msg == WM_DRAWITEM && !wp) {
        DRAWITEMSTRUCT *d = (DRAWITEMSTRUCT *)lp;
        if (d->CtlType == ODT_MENU && (d->itemData == 1 || d->itemData == 2)) {
            int saved = SaveDC(d->hDC);
            BOOL hot = d->itemState & (ODS_HOTLIGHT|ODS_SELECTED);
            HBRUSH bg = CreateSolidBrush(hot ? RGB(41,67,100) : qt_dark);
            FillRect(d->hDC, &d->rcItem, bg);
            DeleteObject(bg);
            SetBkMode(d->hDC, TRANSPARENT);
            SetTextColor(d->hDC, hot ? RGB(255,255,255) : RGB(160,222,255));
            wchar_t label[48];
            if (d->itemData == 1)
                swprintf(label, 48, L"分辨率  %ls  ▾", qt_sizes[qt_profile / 4]);
            else
                swprintf(label, 48, L"帧率  %ls  ▾", qt_rates[qt_profile % 4]);
            DrawTextW(d->hDC,label,-1,&d->rcItem,DT_SINGLELINE|DT_CENTER|DT_VCENTER);
            RestoreDC(d->hDC,saved);
            return TRUE;
        }
    }
    if (msg == WM_COMMAND && !lp && wp >= 4100 && wp < 4108) {
        int item = (int)wp - 4100;
        int next = item < 4 ? item * 4 + qt_profile % 4 : qt_profile / 4 * 4 + item - 4;
        if (next != qt_profile && !qt_quality_exit) {
            SDL_Event quit = { .type = SDL_EVENT_QUIT };
            if (SDL_PushEvent(&quit)) {
                const char *host = getenv("QING_VIEW_HOST");
                if (host && GetForegroundWindow() == hwnd)
                    AllowSetForegroundWindow((DWORD)strtoul(host, NULL, 10));
                BOOL pinned = !qt_temporary_top &&
                              (GetWindowLongPtrW(hwnd,GWL_EXSTYLE) & WS_EX_TOPMOST) != 0;
                qt_quality_exit = 80 + next + (pinned ? 16 : 0);
            }
        }
        return 0;
    }
    if (msg == WM_NCDESTROY) RemoveWindowSubclass(hwnd, qt_quality_proc, id);
    return DefSubclassProc(hwnd, msg, wp, lp);
}

static void qt_quality_menu(SDL_Window *window) {
    qt_wait_end();
    const char *value = getenv("QING_VIEW_PROFILE");
    if (!value) return;
    qt_profile = atoi(value);
    if (qt_profile < 0 || qt_profile >= 16) return;
    HWND hwnd = SDL_GetPointerProperty(SDL_GetWindowProperties(window),
                                      SDL_PROP_WINDOW_WIN32_HWND_POINTER, NULL);
    if (!hwnd || GetMenu(hwnd)) return;
    qt_title = SDL_strdup(SDL_GetWindowTitle(window));
    HMENU menu = CreateMenu(), size = CreatePopupMenu(), fps = CreatePopupMenu();
    qt_frame(hwnd);
    for (int i = 0; i < 4; ++i) {
        AppendMenuW(size, MF_STRING, 4100 + i, qt_sizes[i]);
        AppendMenuW(fps, MF_STRING, 4104 + i, qt_rates[i]);
    }
    CheckMenuRadioItem(size, 4100, 4103, 4100 + qt_profile / 4, MF_BYCOMMAND);
    CheckMenuRadioItem(fps, 4104, 4107, 4104 + qt_profile % 4, MF_BYCOMMAND);
    AppendMenuW(menu, MF_POPUP | MF_OWNERDRAW, (UINT_PTR)size, (LPCWSTR)1);
    AppendMenuW(menu, MF_POPUP | MF_OWNERDRAW, (UINT_PTR)fps, (LPCWSTR)2);
    static HBRUSH brush;
    if (!brush) brush = CreateSolidBrush(qt_dark);
    MENUINFO info = { .cbSize=sizeof info, .fMask=MIM_BACKGROUND, .hbrBack=brush };
    SetMenuInfo(menu, &info);
    if (!SetWindowSubclass(hwnd, qt_quality_proc, 817, 0) || !SetMenu(hwnd, menu)) {
        DestroyMenu(menu);
        return;
    }
    DrawMenuBar(hwnd);
}
