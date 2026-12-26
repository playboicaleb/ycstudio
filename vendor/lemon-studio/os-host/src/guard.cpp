/* Copyright (C) 2026 ItsAlphaNeon
 * SPDX-License-Identifier: GPL-3.0-or-later
 * This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio
 */

// Runs a call into hosted plugin code under a C++ handler (macOS, Linux): the counterpart of guard.c.
//
// A C++ or Objective-C exception a plugin throws and does not catch itself would end the whole process at the first
// Rust `catch_unwind` it reaches. A signal (a bad pointer) still ends it.
#include <exception>

typedef void (*os_host_guarded_fn)(void *);

// Same layout as `guard::Fault`.
struct os_host_fault {
    unsigned int code;
    unsigned short message[256];
};

// `guard.rs`: whether a Rust panic is unwinding this thread.
extern "C" int os_host_panicking();

// Calls `f(ctx)`; returns 1, or 0 with what was thrown in `fault`.
extern "C" int os_host_guarded_call(os_host_guarded_fn f, void *ctx, os_host_fault *fault)
{
    try {
        f(ctx);
        return 1;
    } catch (const std::exception &e) {
        const char *text = e.what();
        int i = 0;
        for (; text && text[i] && i < 255; i++)
            fault->message[i] = (unsigned char)text[i];
        fault->message[i] = 0;
    } catch (...) {
        // A Rust panic unwinds as it would without this frame.
        if (os_host_panicking())
            throw;
    }
    fault->code = 0xE06D7363u; // guard.c's CXX_EXCEPTION
    return 0;
}
