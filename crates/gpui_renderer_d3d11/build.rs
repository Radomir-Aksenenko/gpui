#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]

use std::{env, path::PathBuf};

use gpui_util::shader_build::{self, ShaderBackend};

const SHADER_MODULES: [&str; 9] = [
    "quad",
    "opaque_quad",
    "opaque_gradient",
    "shadow",
    "path_tile",
    "underline",
    "monochrome_sprite",
    "subpixel_sprite",
    "polychrome_sprite",
];

/// Pairs of (entry point suffix, compiled file suffix).
const SHADER_STAGES: [(&str, &str); 2] = [("vertex", "vs"), ("fragment", "ps")];

fn shader_object_name(module: &str, file_suffix: &str) -> String {
    format!("{module}_{file_suffix}.cso")
}

fn shader_object_names() -> impl Iterator<Item = String> {
    SHADER_MODULES.into_iter().flat_map(|module| {
        SHADER_STAGES
            .into_iter()
            .map(move |(_, file_suffix)| shader_object_name(module, file_suffix))
    })
}

/// Builds that target Windows embed precompiled HLSL shaders.
///
/// On Windows they are compiled with `fxc.exe`. Other hosts (e.g. cross-compiling
/// with `cargo-xwin`) have no `fxc.exe`, so set `GPUI_SHADERS_DIR` to a directory
/// containing the `.cso` files (and optional `shaders.sha256` digest) from
/// `gpui_renderer_d3d11`'s `OUT_DIR` in a Windows build with the same HLSL sources.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/shaders.hlsl");
    println!("cargo:rerun-if-env-changed=GPUI_FXC_PATH");
    println!("cargo:rerun-if-env-changed=GPUI_SHADERS_DIR");

    if !env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        return;
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let shader_path =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("src/shaders.hlsl");
    let expected_digest = shader_build::shader_digest(None, &[&shader_path]);

    if shader_build::stage_precompiled_from_env(
        ShaderBackend::D3d11,
        &out_dir,
        &expected_digest,
        shader_object_names(),
    ) {
        return;
    }

    #[cfg(windows)]
    {
        let debug_assertions = env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some();
        shader_compilation::compile_shaders(&shader_path, &out_dir, debug_assertions);
        shader_build::write_shader_digest(&out_dir, &expected_digest);
    }

    #[cfg(not(windows))]
    shader_build::fallback_without_compiler(
        ShaderBackend::D3d11,
        &out_dir,
        &expected_digest,
        shader_object_names(),
    );
}

#[cfg(windows)]
mod shader_compilation {
    use std::{
        path::{Path, PathBuf},
        process::Command,
    };

    pub(super) fn compile_shaders(shader_path: &Path, out_dir: &Path, debug_assertions: bool) {
        let fxc_path = find_fxc_compiler();
        let optimization_flags: &[&str] = if debug_assertions {
            &["/Od", "/Zi"]
        } else {
            &["/O3"]
        };

        for module in super::SHADER_MODULES {
            for (entry_point_suffix, file_suffix) in super::SHADER_STAGES {
                let entry_point = format!("{module}_{entry_point_suffix}");
                let profile = format!("{file_suffix}_4_1");
                let output_path = out_dir.join(super::shader_object_name(module, file_suffix));
                gpui_util::shader_build::run_shader_compiler(
                    Command::new(&fxc_path)
                        .args(["/nologo", "/T", &profile, "/E", &entry_point, "/Fo"])
                        .arg(&output_path)
                        .args(optimization_flags)
                        .arg(shader_path),
                    &format!("HLSL shader ({entry_point})"),
                );
            }
        }
    }

    /// You can set the `GPUI_FXC_PATH` environment variable to specify the path to the fxc.exe compiler.
    fn find_fxc_compiler() -> PathBuf {
        if let Ok(path) = std::env::var("GPUI_FXC_PATH")
            && Path::new(&path).exists()
        {
            return PathBuf::from(path);
        }

        let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap();
        let sdk = find_msvc_tools::find_windows_sdk(&target_arch)
            .unwrap_or_else(|| panic!("Failed to find the Windows SDK"));
        sdk.path()
            .map(|directory| directory.join("fxc.exe"))
            .find(|path| path.is_file())
            .unwrap_or_else(|| {
                panic!(
                    "Failed to find fxc.exe in Windows SDK {}. Set GPUI_FXC_PATH to its location.",
                    sdk.sdk_version()
                )
            })
    }
}
