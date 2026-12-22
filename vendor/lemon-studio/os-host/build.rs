// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Compiles the guard around calls into plugins and sets `cfg(plugin_guard)`: `src/guard.c` (structured exception
//! handling) on Windows MSVC targets, `src/guard.cpp` (C++ exceptions) on macOS and Linux. Elsewhere, or without a
//! compiler, plugin calls are made directly and crashes are not contained.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(plugin_guard)");
    println!("cargo:rerun-if-changed=src/guard.c");
    println!("cargo:rerun-if-changed=src/guard.cpp");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let mut build = cc::Build::new();
    match (var("CARGO_CFG_TARGET_OS").as_str(), var("CARGO_CFG_TARGET_ENV").as_str()) {
        ("windows", "msvc") => build.file("src/guard.c"),
        ("macos" | "linux", _) => build.cpp(true).file("src/guard.cpp"),
        _ => return,
    };
    match build.try_compile("os_host_guard") {
        Ok(()) => println!("cargo::rustc-cfg=plugin_guard"),
        Err(e) => println!("cargo:warning=no compiler for the plugin guard ({e}); plugin crashes will not be contained"),
    }
}
