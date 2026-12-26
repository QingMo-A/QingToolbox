#pragma once
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// A private stdout pipe to the parent viewer only. No text in argv or logcat.
static bool qt_direct_text(const char *text) {
    const char *tag = getenv("QING_INPUT_PIPE");
    if (!tag || !*tag) return false;
    size_t len = strlen(text);
    if (!len) return true;
    if (len > 65536) {
        SDL_ShowSimpleMessageBox(SDL_MESSAGEBOX_ERROR, "Qing Input", "Maximum: 64 KiB", NULL);
        return true;
    }
    char *line = malloc(len * 2 + strlen(tag) + 3);
    if (!line) return true;
    char *p = line;
    *p++ = '\n';
    memcpy(p, tag, strlen(tag));
    p += strlen(tag);
    const char hex[] = "0123456789abcdef";
    for (size_t i = 0; i < len; ++i) {
        unsigned char c = text[i];
        *p++ = hex[c >> 4];
        *p++ = hex[c & 15];
    }
    *p++ = '\n';
    fwrite(line, 1, p - line, stdout);
    fflush(stdout);
    free(line);
    return true;
}

static bool qt_direct_paste(void) {
    const char *tag = getenv("QING_INPUT_PIPE");
    if (!tag || !*tag) return false;
    char *text = SDL_GetClipboardText();
    if (text) {
        qt_direct_text(text);
        SDL_free(text);
    }
    return true;
}
