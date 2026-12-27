//! Puts the icon and the name into waless.exe, where Explorer and Task Manager look for them.

use std::path::PathBuf;
use std::process::Command;

#[path = "src/logo.rs"]
mod logo;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/logo.rs");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("waless.ico"), ico()).unwrap();
    std::fs::write(
        out.join("waless.rc"),
        // Taken from Cargo.toml, so there is one place to change it.
        r#"1 ICON "waless.ico"
1 VERSIONINFO
FILEVERSION @,0
PRODUCTVERSION @,0
{
  BLOCK "StringFileInfo" {
    BLOCK "040904b0" {
      VALUE "FileDescription", "Waless"
      VALUE "ProductName", "Waless"
      VALUE "OriginalFilename", "waless.exe"
      VALUE "FileVersion", "%"
      VALUE "ProductVersion", "%"
    }
  }
  BLOCK "VarFileInfo" { VALUE "Translation", 0x0409, 1200 }
}
"#
        .replace('@', &env!("CARGO_PKG_VERSION").replace('.', ","))
        .replace('%', env!("CARGO_PKG_VERSION")),
    )
    .unwrap();
    let made = Command::new("windres").current_dir(&out).args(["waless.rc", "-O", "coff", "-o", "waless.o"]).status();
    if made.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-link-arg-bins={}", out.join("waless.o").display());
    } else {
        println!("cargo:warning=windres did not run, so waless.exe has no icon");
    }
}

/// The logo in every size Windows asks for, as uncompressed pictures.
fn ico() -> Vec<u8> {
    const SIDES: [u32; 6] = [16, 24, 32, 48, 64, 256];
    let mut head = vec![0, 0, 1, 0, SIDES.len() as u8, 0];
    let mut body = Vec::new();
    for side in SIDES {
        let mask = side.div_ceil(32) * 4 * side;
        let size = 40 + side * side * 4 + mask;
        let at = 6 + 16 * SIDES.len() + body.len();
        // A side of 256 is written as 0.
        head.extend([side as u8, side as u8, 0, 0, 1, 0, 32, 0]);
        head.extend(size.to_le_bytes());
        head.extend((at as u32).to_le_bytes());
        for n in [40, side, side * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            body.extend(n.to_le_bytes());
        }
        // Rows go from the bottom up, in blue, green, red order.
        for row in logo::logo(side).chunks_exact(side as usize * 4).rev() {
            body.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        }
        body.resize(body.len() + mask as usize, 0);
    }
    head.extend(body);
    head
}
