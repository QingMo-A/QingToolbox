#pragma once
#include <stdlib.h>
#include <string.h>
#include "control_msg.h"

static bool
ime_append(struct sc_control_msg *first, const struct sc_control_msg *next) {
    if (next->type != SC_CONTROL_MSG_TYPE_SET_CLIPBOARD || !next->set_clipboard.ime) {
        return false;
    }
    size_t a = strlen(first->set_clipboard.text), b = strlen(next->set_clipboard.text);
    if (a > SC_CONTROL_MSG_CLIPBOARD_TEXT_MAX_LENGTH ||
        b > SC_CONTROL_MSG_CLIPBOARD_TEXT_MAX_LENGTH - a) return false;
    char *joined = realloc(first->set_clipboard.text, a + b + 1);
    if (!joined) return false;
    memcpy(joined + a, next->set_clipboard.text, b + 1);
    first->set_clipboard.text = joined;
    return true;
}
