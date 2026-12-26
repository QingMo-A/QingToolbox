#include "quality.h"
#include <stdio.h>

int main(void) {
    if (!SDL_Init(SDL_INIT_VIDEO)) return 1;
    if (getenv("QING_TEST_WAIT")) {
        qt_wait_begin();
        if (!qt_wait) return 8;
        HWND waiting = SDL_GetPointerProperty(SDL_GetWindowProperties(qt_wait),
                                               SDL_PROP_WINDOW_WIN32_HWND_POINTER, NULL);
        SendMessageW(waiting, WM_CLOSE, 0, 0);
        if (!SDL_HasEvent(SDL_EVENT_QUIT)) return 9;
        SDL_FlushEvent(SDL_EVENT_QUIT);
    }
    SDL_Window *w = SDL_CreateWindow("Quality test", 480, 640, SDL_WINDOW_HIDDEN);
    if (!w) return 2;
    HWND hwnd = SDL_GetPointerProperty(SDL_GetWindowProperties(w),
                                     SDL_PROP_WINDOW_WIN32_HWND_POINTER, NULL);
    qt_quality_menu(w);
    if (qt_wait || SDL_HasEvent(SDL_EVENT_QUIT)) return 10;
    HMENU menu = GetMenu(hwnd);
    if (!menu || GetMenuItemCount(menu) != 2) return 3;
    BOOL pinned = getenv("QING_TEST_PIN") != NULL;
    if (pinned) SetWindowPos(hwnd, HWND_TOPMOST,0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE);
    if (getenv("QING_TEST_FRONT")) {
        SDL_ShowWindow(w);
        HWND other = CreateWindowExW(0,L"STATIC",L"Test cover",WS_POPUP|WS_VISIBLE,
                                     100,100,120,90,NULL,NULL,NULL,NULL);
        if (!other) return 11;
        SetForegroundWindow(other);
        qt_present(w);
        if (qt_temporary_top) {
            SendMessageW(hwnd, WM_COMMAND, 4100 + (qt_profile/4 + 1)%4, 0);
            if (qt_quality_exit < 80 || qt_quality_exit >= 96) return 14;
            qt_quality_exit = 0;
            SDL_FlushEvent(SDL_EVENT_QUIT);
        }
        if (GetForegroundWindow()!=hwnd && !(GetWindowLongPtrW(hwnd,GWL_EXSTYLE)&WS_EX_TOPMOST)) return 13;
        Uint64 until = SDL_GetTicks() + 1600;
        while (SDL_GetTicks() < until) { SDL_PumpEvents(); SDL_Delay(10); }
        BOOL blocked = FALSE;
        for (HWND above = GetWindow(hwnd,GW_HWNDPREV); above; above = GetWindow(above,GW_HWNDPREV))
            if (above == other) blocked = TRUE;
        printf("covered=%d foreground=%d pinned=%d\n",blocked,GetForegroundWindow()==hwnd,
               !!(GetWindowLongPtrW(hwnd,GWL_EXSTYLE)&WS_EX_TOPMOST));
        if (blocked || !!(GetWindowLongPtrW(hwnd,GWL_EXSTYLE)&WS_EX_TOPMOST) != pinned) return 12;
        DestroyWindow(other);
    }
    for (int item = 0; item < 8; item++) {
        int current = item < 4 ? qt_profile / 4 : qt_profile % 4;
        HMENU group = GetSubMenu(menu, item / 4);
        if (GetMenuItemID(group, item % 4) != 4100u + item) return 4;
        if (!!(GetMenuState(group, item % 4, MF_BYPOSITION) & MF_CHECKED) != (current == item % 4)) return 5;
        qt_quality_exit = 0;
        SDL_FlushEvent(SDL_EVENT_QUIT);
        SendMessageW(hwnd, WM_COMMAND, 4100 + item, 0);
        int next = item < 4 ? item * 4 + qt_profile % 4 : qt_profile / 4 * 4 + item % 4;
        if (qt_quality_exit != (next == qt_profile ? 0 : 80 + next + (pinned ? 16 : 0))) return 6;
        if (SDL_HasEvent(SDL_EVENT_QUIT) != (next != qt_profile)) return 7;
    }
    SDL_DestroyWindow(w);
    SDL_Quit();
    return 0;
}
