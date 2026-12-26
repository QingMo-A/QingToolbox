// Exercise the actual patched SDL handler with a fake controller (no real device input).
#include "input_manager.h"
#include "screen.h"
#include "ime-batch.h"
#include "shortcut_mod.h"
#include <SDL3/SDL.h>
#include <stdlib.h>
#include <string.h>
#include "direct.h"

static SDL_Window *focused;
static int pasted, typed, failed;
static bool enqueue(struct sc_controller *controller, const struct sc_control_msg *msg) {
    ++pasted;
    if (msg->type != SC_CONTROL_MSG_TYPE_SET_CLIPBOARD || !msg->set_clipboard.paste || !msg->set_clipboard.ime
        || strcmp(msg->set_clipboard.text, "中文🌙")) failed = 1;
    free(msg->set_clipboard.text);
    return true;
}
static void type_ascii(struct sc_key_processor *kp, const struct sc_text_event *evt) {
    ++typed;
    if (strcmp(evt->text,"a")) failed = 1;
}
#define SDL_GetKeyboardFocus() focused
#define SDL_GetModState() 0
#define sc_controller_push_msg enqueue
#include "ime-handler.inc"

int main(void) {
    struct sc_control_msg first = {.type = SC_CONTROL_MSG_TYPE_SET_CLIPBOARD};
    first.set_clipboard.text = strdup("中");
    first.set_clipboard.ime = true;
    struct sc_control_msg next = first;
    next.set_clipboard.text = "文";
    if (!ime_append(&first, &next)) return 1;
    next.set_clipboard.text = "🌙";
    if (!ime_append(&first, &next) || strcmp(first.set_clipboard.text, "中文🌙")) return 1;
    next.set_clipboard.ime = false;
    if (ime_append(&first, &next)) return 1;
    next.type = SC_CONTROL_MSG_TYPE_INJECT_KEYCODE;
    if (ime_append(&first, &next)) return 1;
    free(first.set_clipboard.text);
    struct sc_key_processor_ops ops = {.process_text = type_ascii};
    struct sc_key_processor kp = {.ops = &ops};
    struct sc_screen screen = {0};
    screen.window = (SDL_Window *) &screen;
    struct sc_input_manager im = {.kp = &kp, .screen = &screen, .controller = (struct sc_controller *) &screen};
    SDL_TextInputEvent event = {.text = "中文🌙"};
    sc_input_manager_process_text_input(&im,&event);
    focused = screen.window;
    sc_input_manager_process_text_input(&im,&event);
    event.text = "a";
    sc_input_manager_process_text_input(&im,&event);
    _putenv_s("QING_INPUT_PIPE", "test:");
    event.text = "中文🌙";
    sc_input_manager_process_text_input(&im,&event);
    _putenv_s("QING_INPUT_PIPE", "");
    screen.paused = true;
    sc_input_manager_process_text_input(&im,&event);
    return failed || typed != 1 || pasted != 1;
}
