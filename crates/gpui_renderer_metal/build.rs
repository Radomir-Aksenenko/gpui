#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]

use std::{
    env,
    path::{Path, PathBuf},
};

use cbindgen::Config;
use gpui_util::shader_build;

const PLACEHOLDER_SHADERS: [&str; 2] = ["shaders.metallib", "stitched_shaders.metal"];

/// Builds that target Apple platforms embed compiled Metal shaders.
///
/// On macOS they are compiled with `xcrun metal` and `xcrun metallib`. Other hosts
/// (e.g. cross-compiling from Linux) have no Metal toolchain, so set `GPUI_SHADERS_DIR`
/// to a directory containing `shaders.metallib` (and optional `shaders.sha256` digest)
/// from `gpui_renderer_metal`'s `OUT_DIR` in a macOS build, or enable the
/// `runtime_shaders` feature to stitch `scene.h` and `shaders.metal` on any host.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/shaders.metal");
    println!("cargo:rerun-if-env-changed=DOCS_RS");
    println!("cargo:rerun-if-env-changed=GPUI_SHADERS_DIR");

    let targets_apple =
        env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| matches!(os.as_str(), "macos" | "ios"));
    if !targets_apple {
        return;
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));

    // docs.rs builds Apple targets on a Linux host, which has no Metal compiler.
    // Rustdoc only needs the files that `metal_renderer` includes to exist.
    if env::var_os("DOCS_RS").is_some() {
        shader_build::write_placeholder_shaders(&out_dir, PLACEHOLDER_SHADERS);
        return;
    }

    let crate_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let shader_path = crate_dir.join("src/shaders.metal");
    let header_path = generate_shader_bindings(&crate_dir, &out_dir);

    #[cfg(feature = "runtime_shaders")]
    {
        emit_stitched_shaders(&header_path, &shader_path, &out_dir);
    }

    #[cfg(not(feature = "runtime_shaders"))]
    {
        let (target_platform, _, _) = metal_target();
        let expected_digest =
            shader_build::shader_digest(Some(target_platform), &[&header_path, &shader_path]);

        if shader_build::stage_precompiled_from_env(
            shader_build::ShaderBackend::Metal,
            &out_dir,
            &expected_digest,
            ["shaders.metallib"],
        ) {
            return;
        }

        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            apple_build::compile_metal_shaders(&header_path, &shader_path, &out_dir);
            shader_build::write_shader_digest(&out_dir, &expected_digest);
        }

        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        shader_build::fallback_without_compiler(
            shader_build::ShaderBackend::Metal,
            &out_dir,
            &expected_digest,
            PLACEHOLDER_SHADERS,
        );
    }
}

/// Build scripts run on the host, so the target platform comes from Cargo's environment rather
/// than `cfg!`. `CARGO_CFG_TARGET_ENV` identifies simulators (`x86_64-apple-ios` has no `-sim`
/// suffix).
#[cfg(not(feature = "runtime_shaders"))]
fn metal_target() -> (&'static str, &'static str, &'static str) {
    let target_os =
        env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets CARGO_CFG_TARGET_OS for build scripts");
    let target_env = env::var("CARGO_CFG_TARGET_ENV")
        .expect("Cargo sets CARGO_CFG_TARGET_ENV for build scripts");
    match (target_os.as_str(), target_env.as_str()) {
        ("macos", _) => ("macos", "macosx", "-mmacosx-version-min=12.0"),
        ("ios", "sim") => (
            "ios-sim",
            "iphonesimulator",
            "-mios-simulator-version-min=15.0",
        ),
        ("ios", "") => ("ios", "iphoneos", "-mios-version-min=15.0"),
        _ => panic!(
            "unsupported Metal shader target: target_os={target_os}, target_env={target_env}"
        ),
    }
}

fn generate_shader_bindings(crate_dir: &Path, out_dir: &Path) -> PathBuf {
    let output_path = out_dir.join("scene.h");
    let gpui_dir = find_gpui_crate_dir();

    let mut config = Config {
        include_guard: Some("SCENE_H".into()),
        language: cbindgen::Language::C,
        // Metal is C++, where an enum with a fixed size cannot also be a typedef.
        cpp_compat: true,
        no_includes: true,
        ..Default::default()
    };
    config.export.include.extend([
        "Bounds".into(),
        "Corners".into(),
        "Edges".into(),
        "Size".into(),
        "Pixels".into(),
        "Hsla".into(),
        "ContentMask".into(),
        "Uniforms".into(),
        "AtlasTile".into(),
        "GlobalInputIndex".into(),
        "PathTileInputIndex".into(),
        "PathTile".into(),
        "PathCurve".into(),
        "PathPaint".into(),
        "ShadowInputIndex".into(),
        "Shadow".into(),
        "QuadInputIndex".into(),
        "Underline".into(),
        "UnderlineInputIndex".into(),
        "Quad".into(),
        "BorderStyle".into(),
        "CornerCurve".into(),
        "SpriteInputIndex".into(),
        "MonochromeSprite".into(),
        "PolychromeSprite".into(),
        "SurfaceInputIndex".into(),
        "SurfaceBounds".into(),
        "TransformationMatrix".into(),
    ]);
    config.no_includes = true;
    config.enumeration.prefix_with_name = true;

    let mut builder = cbindgen::Builder::new();

    // Source files from gpui that define types used in shaders
    let gpui_src_paths = [
        gpui_dir.join("src/scene.rs"),
        gpui_dir.join("src/path.rs"),
        gpui_dir.join("src/transformation.rs"),
        gpui_dir.join("src/geometry.rs"),
        gpui_dir.join("src/color.rs"),
        gpui_dir.join("src/atlas.rs"),
    ];

    // Source files from this crate
    let local_src_paths = [crate_dir.join("src/metal_renderer.rs")];

    for src_path in gpui_src_paths.iter().chain(local_src_paths.iter()) {
        println!("cargo:rerun-if-changed={}", src_path.display());
        builder = builder.with_src(src_path);
    }

    builder
        .with_config(config)
        .generate()
        .expect("Unable to generate bindings")
        .write_to_file(&output_path);

    output_path
}

/// Returns the source directory of the `gpui` package that Cargo resolved,
/// including one replaced with `[patch]`.
///
/// `gpui` declares `links = "gpui"`, and its build script passes its
/// manifest directory as `root` metadata, which Cargo exposes here as
/// `DEP_GPUI_ROOT`. A build script must not run `cargo metadata` instead:
/// the outer Cargo holds the package cache lock that the nested command
/// waits for.
fn find_gpui_crate_dir() -> PathBuf {
    println!("cargo::rerun-if-env-changed=DEP_GPUI_ROOT");
    let root = env::var_os("DEP_GPUI_ROOT")
        .expect("gpui's build script passes its source directory as `root` metadata");
    PathBuf::from(root)
}

/// To enable runtime compilation, we need to "stitch" the shaders file with the generated header
/// so that it is self-contained.
#[cfg(feature = "runtime_shaders")]
fn emit_stitched_shaders(header_path: &Path, shader_path: &Path, out_dir: &Path) {
    let header_contents = std::fs::read_to_string(header_path)
        .unwrap_or_else(|error| panic!("Failed to read {}: {error}", header_path.display()));
    let shader_contents = std::fs::read_to_string(shader_path)
        .unwrap_or_else(|error| panic!("Failed to read {}: {error}", shader_path.display()));
    let stitched_contents = format!("{header_contents}\n{shader_contents}");
    let out_path = out_dir.join("stitched_shaders.metal");
    std::fs::write(&out_path, stitched_contents)
        .unwrap_or_else(|error| panic!("Failed to write {}: {error}", out_path.display()));
}

#[cfg(all(
    any(target_os = "macos", target_os = "ios"),
    not(feature = "runtime_shaders")
))]
mod apple_build {
    use std::{env, ffi::OsString, path::Path, process::Command};

    pub(super) fn compile_metal_shaders(header_path: &Path, shader_path: &Path, out_dir: &Path) {
        println!("cargo:rerun-if-env-changed=SDKROOT");
        println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");

        let (platform, sdk, minimum_version_argument) = super::metal_target();
        let sdk = if platform == "macos" {
            env::var_os("SDKROOT").unwrap_or_else(|| OsString::from(sdk))
        } else {
            OsString::from(sdk)
        };

        let air_output_path = out_dir.join("shaders.air");
        let metallib_output_path = out_dir.join("shaders.metallib");

        // The metal compiler records the resolved absolute path of its input
        // unconditionally, and on macOS 12+ both `metal` and `metallib` also
        // record their working directory. Stage the input and run both tools
        // inside OUT_DIR so no checkout path is embedded in the metallib.
        let staged_shader_path = out_dir.join("shaders.metal");
        std::fs::copy(shader_path, &staged_shader_path).unwrap();

        let xcrun = |tool| {
            let mut cmd = Command::new("xcrun");
            cmd.current_dir(out_dir).arg("-sdk").arg(&sdk).arg(tool);
            cmd
        };
        gpui_util::shader_build::run_shader_compiler(
            xcrun("metal")
                .args(["-gline-tables-only", minimum_version_argument, "-MO", "-c"])
                .arg(&staged_shader_path)
                .args(["-include", header_path.to_str().unwrap(), "-o"])
                .arg(&air_output_path),
            "metal shader",
        );
        gpui_util::shader_build::run_shader_compiler(
            xcrun("metallib")
                .arg(&air_output_path)
                .arg("-o")
                .arg(metallib_output_path),
            "metallib",
        );

        // Nothing reads the .air intermediate after this point.
        std::fs::remove_file(&air_output_path).unwrap();
    }
}
