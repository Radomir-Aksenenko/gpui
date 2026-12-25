use std::{env, fmt::Write as _, fs, path::Path};

pub const SHADER_DIGEST_FILE: &str = "shaders.sha256";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderBackend {
    D3d11,
    Metal,
}

impl ShaderBackend {
    fn meta(self) -> [&'static str; 6] {
        match self {
            Self::D3d11 => [
                "D3D11",
                "d3d11",
                "Windows",
                "fxc.exe, which only runs on Windows",
                "the .cso files",
                "gpui_renderer_d3d11's OUT_DIR in a Windows",
            ],
            Self::Metal => [
                "Metal",
                "metal",
                "Apple targets",
                "xcrun metal, which only runs on macOS",
                "shaders.metallib",
                "gpui_renderer_metal's OUT_DIR in a macOS",
            ],
        }
    }
}

/// Computes a line-ending-independent SHA-256 hex digest over an optional target
/// prefix and one or more shader input files separated by NUL bytes.
pub fn shader_digest(prefix: Option<&str>, shader_inputs: &[&Path]) -> String {
    let mut input = Vec::new();
    if let Some(prefix) = prefix {
        input.extend_from_slice(prefix.as_bytes());
        input.push(0);
    }
    for (index, path) in shader_inputs.iter().enumerate() {
        if index > 0 {
            input.push(0);
        }
        let bytes = fs::read(path)
            .unwrap_or_else(|error| panic!("Failed to read {}: {error}", path.display()));
        input.extend(bytes.into_iter().filter(|&byte| byte != b'\r'));
    }
    sha256_hex(&input)
}

fn write_file(path: &Path, contents: impl AsRef<[u8]>) {
    fs::write(path, contents)
        .unwrap_or_else(|error| panic!("Failed to write {}: {error}", path.display()));
}

pub fn write_shader_digest(out_dir: &Path, digest: &str) {
    write_file(&out_dir.join(SHADER_DIGEST_FILE), format!("{digest}\n"));
}

pub fn write_placeholder_shaders<I: IntoIterator<Item: AsRef<Path>>>(out_dir: &Path, files: I) {
    for file in files {
        write_file(&out_dir.join(file), []);
    }
}

pub fn stage_precompiled_from_env<I: IntoIterator<Item: AsRef<Path>>>(
    backend: ShaderBackend,
    out_dir: &Path,
    digest: &str,
    artifacts: I,
) -> bool {
    env::var_os("GPUI_SHADERS_DIR").is_some_and(|dir| {
        copy_precompiled_shaders(backend, Path::new(&dir), out_dir, digest, artifacts);
        true
    })
}

pub fn copy_precompiled_shaders<I: IntoIterator<Item: AsRef<Path>>>(
    backend: ShaderBackend,
    shaders_dir: &Path,
    out_dir: &Path,
    expected_digest: &str,
    artifacts: I,
) {
    println!("cargo:rerun-if-changed={}", shaders_dir.display());
    let digest_path = shaders_dir.join(SHADER_DIGEST_FILE);
    if digest_path.is_file() {
        let actual = fs::read_to_string(&digest_path)
            .unwrap_or_else(|error| panic!("Failed to read {}: {error}", digest_path.display()));
        let actual = actual.trim();
        let [name, tag, ..] = backend.meta();
        let dir = shaders_dir.display();
        let short = &expected_digest[..12];
        assert_eq!(
            actual, expected_digest,
            "Precompiled {name} shaders in {dir} are stale (expected digest {expected_digest}, \
             found {actual}). Update GPUI_SHADERS_DIR to release shaders-{tag}-{short}",
        );
    }
    for artifact in artifacts {
        let artifact = artifact.as_ref();
        let source = shaders_dir.join(artifact);
        fs::copy(&source, out_dir.join(artifact)).unwrap_or_else(|error| {
            panic!(
                "Failed to copy {} from GPUI_SHADERS_DIR: {error}",
                source.display()
            )
        });
    }
}

pub fn fallback_without_compiler<I: IntoIterator<Item: AsRef<Path>>>(
    backend: ShaderBackend,
    out_dir: &Path,
    expected_digest: &str,
    placeholders: I,
) {
    if env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some() {
        write_placeholder_shaders(out_dir, placeholders);
    } else {
        let [_, tag, target, compiler, files, origin] = backend.meta();
        let short = &expected_digest[..12];
        panic!(
            "Release builds for {target} compile shaders with {compiler}. Set GPUI_SHADERS_DIR \
             to a directory containing {files} (matching shader digest {expected_digest}, release \
             shaders-{tag}-{short}) from {origin} build."
        );
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "build scripts invoke platform shader compilers synchronously"
)]
pub fn run_shader_compiler(command: &mut std::process::Command, label: &str) {
    match command.output() {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            println!("cargo::error={label} compilation failed:\n{stderr}");
            std::process::exit(1);
        }
        Err(error) => {
            println!("cargo::error=Failed to run {label} compiler: {error}");
            std::process::exit(1);
        }
    }
}

pub fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (input.len() as u64) * 8;
    let mut padded = Vec::with_capacity((input.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = [w[i - 16], s0, w[i - 7], s1]
                .into_iter()
                .fold(0, u32::wrapping_add);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = [h, s1, ch, K[i], w[i]]
                .into_iter()
                .fold(0, u32::wrapping_add);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let temp2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            let (na, ne) = (temp1.wrapping_add(temp2), d.wrapping_add(temp1));
            [a, b, c, d, e, f, g, h] = [na, a, b, c, ne, e, f, g];
        }
        for (slot, delta) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    state
        .into_iter()
        .fold(String::with_capacity(64), |mut out, word| {
            write!(&mut out, "{word:08x}").unwrap();
            out
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_digest_normalizes_crlf_and_stages_verified_or_placeholder_artifacts() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let dir = env::temp_dir().join(format!("gpui-shader-build-{}", std::process::id()));
        let _cleanup = crate::defer(|| drop(fs::remove_dir_all(&dir)));
        let (src, out) = (dir.join("src"), dir.join("out"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&out).unwrap();

        let (lf, crlf) = (dir.join("a.hlsl"), dir.join("b.hlsl"));
        fs::write(&lf, b"void k() {\n}\n").unwrap();
        fs::write(&crlf, b"void k() {\r\n}\r\n").unwrap();
        let digest = shader_digest(None, &[&lf]);
        assert_eq!(digest, shader_digest(None, &[&crlf]));
        assert_eq!(
            shader_digest(Some("macos"), &[&crlf, &lf]),
            sha256_hex(b"macos\0void k() {\n}\n\0void k() {\n}\n"),
        );

        write_shader_digest(&src, &digest);
        fs::write(src.join("q.cso"), b"code").unwrap();
        copy_precompiled_shaders(ShaderBackend::D3d11, &src, &out, &digest, ["q.cso"]);
        assert_eq!(fs::read(out.join("q.cso")).unwrap(), b"code");

        let stale = sha256_hex(b"other");
        let err = std::panic::catch_unwind(|| {
            copy_precompiled_shaders(ShaderBackend::Metal, &src, &out, &stale, ["q.cso"]);
        })
        .unwrap_err();
        let msg = err.downcast_ref::<String>().unwrap();
        assert!(msg.contains("Precompiled Metal shaders") && msg.contains(&stale[..12]));

        write_placeholder_shaders(&out, ["s.metallib"]);
        assert_eq!(fs::read(out.join("s.metallib")).unwrap(), b"");
    }
}
