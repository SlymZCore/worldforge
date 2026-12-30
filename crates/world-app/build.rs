//! Compiles for the graphics card the functions that draw tiles, from the very sources of the program:
//! Rust -> LLVM code of the whole program -> what the kernels reach -> PTX. Without `clang` (that of
//! llvm-mingw, already needed to link), the program is built all the same & draws with the processor.
//! `WORLDFORGE_NO_CARD=1` skips this (~30 s) while working on something else; set when the program runs, it
//! draws with the processor.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

include!("build_icon.rs");

fn main() {
    embed_icon();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let crates = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).parent().unwrap().to_path_buf();
    for name in ["world-core", "world-sim", "world-render", "world-kernel"] {
        println!("cargo:rerun-if-changed={}", crates.join(name).join("src").display());
        println!("cargo:rerun-if-changed={}", crates.join(name).join("Cargo.toml").display());
    }
    println!("cargo:rerun-if-changed={}", crates.join("world-kernel/kernel.c").display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=WORLDFORGE_NO_CARD");
    let ptx = out.join("kernel.ptx");
    let _ = fs::remove_file(&ptx);
    let made = if env::var_os("WORLDFORGE_NO_CARD").is_some() { Err("not wanted".to_string()) } else { compile(&crates.join("world-kernel"), &out, &ptx) };
    if let Err(why) = made {
        println!("cargo:warning=no code for the graphics card, the processor will draw: {why}");
        fs::write(&ptx, "").unwrap();
    }
}

fn run(c: &mut Command) -> Result<(), String> {
    let done = c.output().map_err(|e| format!("{:?}: {e}", c.get_program()))?;
    if done.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&done.stderr);
    let first = text.lines().position(|l| l.contains("error")).unwrap_or(0);
    Err(format!("{:?}: {}", c.get_program(), text.lines().skip(first).take(6).collect::<Vec<_>>().join(" | ")))
}

fn compile(kernel: &Path, out: &Path, ptx: &Path) -> Result<(), String> {
    // 1. The whole program, as LLVM code for a plain 64-bit processor
    let target = out.join("card");
    let marker = kernel.join("src/lib.rs");
    let mut cargo = Command::new(env::var("CARGO").unwrap());
    // Nothing of the way this build was called may leak into the other one.
    for (k, _) in env::vars().filter(|(k, _)| k.starts_with("CARGO") && k != "CARGO_HOME" || k == "RUSTFLAGS" || k == "TARGET" || k == "HOST" || k == "OPT_LEVEL" || k == "PROFILE") {
        cargo.env_remove(k);
    }
    // The code is only written when the crate is compiled.
    let _ = fs::remove_dir_all(target.join("release/.fingerprint"));
    let now = fs::read(&marker).map_err(|e| e.to_string())?;
    let copy = out.join("kernel-crate");
    fs::create_dir_all(copy.join("src")).map_err(|e| e.to_string())?;
    let manifest = fs::read_to_string(kernel.join("Cargo.toml")).map_err(|e| e.to_string())?;
    let render = kernel.parent().unwrap().join("world-render").display().to_string().replace('\\', "/");
    fs::write(copy.join("Cargo.toml"), manifest.replace("../world-render", &render)).map_err(|e| e.to_string())?;
    fs::write(copy.join("src/lib.rs"), now).map_err(|e| e.to_string())?;
    fs::copy(kernel.parent().unwrap().parent().unwrap().join("Cargo.lock"), copy.join("Cargo.lock")).map_err(|e| e.to_string())?;
    run(cargo.args(["build", "--release", "--offline"]).current_dir(&copy).env("CARGO_TARGET_DIR", &target)
        .env("RUSTFLAGS", "-C target-cpu=x86-64 -C no-vectorize-loops -C no-vectorize-slp -C save-temps"))?;
    let mut newest = None;
    find(&target.join("release"), &mut |p| {
        let name = p.file_name().unwrap().to_string_lossy();
        if name.contains("world_kernel") && name.ends_with("after-restriction.bc") {
            let t = p.metadata().and_then(|m| m.modified()).ok();
            if newest.as_ref().is_none_or(|(old, _)| t > *old) {
                newest = Some((t, p.to_path_buf()));
            }
        }
    });
    let (_, code) = newest.ok_or("no LLVM code")?;

    // 2. What the kernels reach, freed from what belongs to the processor
    let clang = || Command::new("clang");
    let (all, few) = (out.join("all.ll"), out.join("few.ll"));
    run(clang().args(["-x", "ir"]).arg(&code).args(["-S", "-emit-llvm", "-O0", "-Xclang", "-disable-llvm-passes", "-Wno-override-module", "-o"]).arg(&all))?;
    let source = fs::read_to_string(kernel.join("../world-render/src/kernel.rs")).map_err(|e| e.to_string())?;
    let names: Vec<&str> = source.split("fn wf_").skip(1).map(|s| s.split('(').next().unwrap()).collect();
    let text = String::from_utf8_lossy(&fs::read(&all).map_err(|e| e.to_string())?).into_owned();
    fs::write(&few, prune(&text, &names)?).map_err(|e| e.to_string())?;
    drop(text);
    let _ = fs::remove_file(&all);

    // 3. Code of the card
    fs::write(out.join("entries.h"), names.iter().map(|n| format!("ENTRY({n})\n")).collect::<String>()).map_err(|e| e.to_string())?;
    let card = ["--target=nvptx64-nvidia-cuda", "-march=sm_75", "-Xclang", "-target-feature", "-Xclang", "+ptx70", "-nogpulib", "-ffp-contract=off", "-Wno-override-module"];
    let (shell, body) = (out.join("shell.bc"), out.join("body.bc"));
    run(clang().args(card).args(["-O2", "-ffreestanding", "-c", "-emit-llvm", "-I"]).arg(out).arg(kernel.join("kernel.c")).arg("-o").arg(&shell))?;
    run(clang().args(card).args(["-x", "ir"]).arg(&few).args(["-c", "-emit-llvm", "-Xclang", "-disable-llvm-passes", "-o"]).arg(&body))?;
    // Calls are slow on the card: everything is inlined.
    run(clang().args(card).args(["-O3", "-mllvm", "-inline-threshold=100000", "-x", "ir"]).arg(&shell).args(["-Xclang", "-mlink-builtin-bitcode", "-Xclang"]).arg(&body).args(["-S", "-o"]).arg(ptx))?;
    let made = fs::read_to_string(ptx).map_err(|e| e.to_string())?;
    if let Some(lost) = made.lines().find(|l| l.contains(".extern .func")) {
        return Err(format!("the card lacks a function: {lost}"));
    }
    Ok(())
}

fn find(dir: &Path, f: &mut impl FnMut(&Path)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { find(&p, f) } else { f(&p) }
    }
}

/// Mathematics of `kernel.c` that stand for those of the processor.
const MATHS: [(&str, &str); 22] = [
    ("llvm.pow.f32", "wf_powf"), ("llvm.exp.f32", "wf_expf"), ("llvm.exp2.f32", "wf_exp2f"), ("llvm.log.f32", "wf_logf"),
    ("llvm.log2.f32", "wf_log2f"), ("llvm.sin.f32", "wf_sinf"), ("llvm.cos.f32", "wf_cosf"), ("llvm.tan.f32", "wf_tanf"),
    ("llvm.sin.f64", "wf_sin"), ("llvm.cos.f64", "wf_cos"), ("llvm.powi.f32.i32", "wf_powif"), ("hypotf", "wf_hypotf"),
    ("atan2f", "wf_atan2f"), ("atan2", "wf_atan2"), ("asinf", "wf_asinf"), ("acosf", "wf_acosf"), ("tanf", "wf_tanf"),
    ("tanhf", "wf_tanhf"), ("fmodf", "wf_fmodf"), ("exp2f", "wf_exp2f"), ("powf", "wf_powf"), ("expf", "wf_expf"),
];

/// Keeps the functions & constants that the entry points reach. Those that only report errors stop the kernel.
fn prune(text: &str, entries: &[&str]) -> Result<String, String> {
    let (mut defined, mut declared, mut constants, mut types) = (HashMap::new(), HashMap::new(), HashMap::new(), String::new());
    let mut order = Vec::new();
    let mut lines = text.lines();
    let mut open: Option<(&str, Vec<&str>)> = None;
    for line in &mut lines {
        if let Some((name, body)) = &mut open {
            body.push(line);
            if line.starts_with('}') {
                order.push(*name);
                defined.insert(*name, std::mem::take(body));
                open = None;
            }
        } else if line.starts_with("define ") {
            open = Some((symbols(line).next().ok_or("function without a name")?, vec![line]));
        } else if line.starts_with("declare ") {
            declared.insert(symbols(line).next().unwrap_or(""), line);
        } else if line.starts_with('@') {
            constants.insert(symbols(line).next().unwrap_or(""), line);
        } else if line.starts_with('%') && line.contains(" = type ") {
            types.push_str(line);
            types.push('\n');
        }
    }
    const STOPS: [&str; 14] = ["panick", "panic_", "_fail", "unwrap_failed", "expect_failed", "handle_alloc_error", "slice_index", "alloc7raw_vec", "begin_unwind", "3fmt", "rust_eh", "__rust_alloc", "__rust_dealloc", "__rustc"];
    let stops = |n: &str| STOPS.iter().any(|s| n.contains(s));
    let roots: Vec<String> = entries.iter().map(|e| format!("wf_{e}")).collect();
    let mut todo: Vec<&str> = roots.iter().map(String::as_str).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    while let Some(name) = todo.pop() {
        if !seen.insert(name) || stops(name) {
            continue;
        }
        if let Some(body) = defined.get(name) {
            for line in body.iter().filter(|l| kept(l)) {
                // Handlers of errors do not count.
                let line = if line.starts_with("define ") { line.split(" personality ").next().unwrap() } else { line };
                todo.extend(symbols(line));
            }
        } else if let Some(line) = constants.get(name) {
            todo.extend(symbols(line).skip(1));
        }
        // Anything else is declared elsewhere, or is an `@` in some text.
    }
    let mut out = String::from("target datalayout = \"e-p6:32:32-i64:64-i128:128-i256:256-v16:16-v32:32-n16:32:64\"\ntarget triple = \"nvptx64-nvidia-cuda\"\ndeclare void @wf_trap() noreturn\n");
    out.push_str(&types);
    let mut all: Vec<&str> = seen.iter().copied().collect();
    all.sort_unstable();
    for name in &all {
        if let Some(line) = constants.get(name) {
            out.push_str(&clean(line));
        } else if let (Some(line), false) = (declared.get(name), defined.contains_key(name)) {
            out.push_str(&clean(line));
        } else {
            continue;
        }
        out.push('\n');
    }
    for name in order.iter().filter(|n| seen.contains(*n)) {
        let body = &defined[name];
        let mut head = clean(body[0]);
        if !roots.iter().any(|r| r == name) {
            for word in ["hidden ", "protected ", "weak_odr ", "linkonce_odr ", "available_externally ", "weak ", "internal "] {
                head = head.replacen(&format!("define {word}"), "define ", 1);
            }
            head = head.replacen("define ", "define internal ", 1);
        }
        out.push_str(&head);
        out.push('\n');
        if stops(name) {
            out.push_str("  call void @wf_trap()\n  unreachable\n}\n");
            continue;
        }
        for line in body[1..].iter().filter(|l| kept(l)) {
            out.push_str(&clean(line));
            out.push('\n');
        }
    }
    Ok(out)
}

fn kept(line: &str) -> bool {
    !line.contains("#dbg_") && !line.contains("noalias.scope.decl") && !line.trim_start().starts_with(';')
}

fn is_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'$')
}

/// Names of the functions & constants of a line.
fn symbols(line: &str) -> impl Iterator<Item = &str> {
    let mut rest = line;
    std::iter::from_fn(move || loop {
        rest = &rest[rest.find('@')? + 1..];
        let end = if rest.starts_with('"') { rest[1..].find('"')? + 2 } else { rest.bytes().position(|c| !is_name(c)).unwrap_or(rest.len()) };
        if end > 0 {
            let name = &rest[..end];
            rest = &rest[end..];
            return Some(name);
        }
    })
}

/// A line without notes, conventions & attributes of the processor.
fn clean(line: &str) -> String {
    let line = if line.starts_with("define ") && line.contains(" personality ") { format!("{} {{", line.split(" personality ").next().unwrap()) } else { line.to_string() };
    let mut s = line;
    for word in [" unnamed_addr", " local_unnamed_addr", " dllimport", " dso_local", " uwtable"] {
        s = s.replace(word, "");
    }
    for word in ["fastcc ", "coldcc ", "preserve_mostcc ", "preserve_nonecc ", "tailcc "] {
        s = s.replace(word, "");
    }
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    let digits = |mut k: usize| {
        let from = k;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        (k > from).then_some(k)
    };
    while i < b.len() {
        // Text of constants is left alone.
        if b[i] == b'"' {
            let end = s[i + 1..].find('"').map_or(b.len(), |e| i + e + 2);
            out.push_str(&s[i..end]);
            i = end;
            continue;
        }
        if s[i..].starts_with(", section \"") {
            i += 11 + s[i + 11..].find('"').map_or(0, |e| e + 1);
            continue;
        }
        if s[i..].starts_with(" comdat") {
            i += 7;
            if b.get(i) == Some(&b'(') {
                i += s[i..].find(')').map_or(0, |e| e + 1);
            }
            continue;
        }
        if s[i..].starts_with(" #") {
            if let Some(end) = digits(i + 2) {
                i = end;
                continue;
            }
        }
        // `, !note !12` or ` !note !{}`
        let at = if s[i..].starts_with(", !") { i + 3 } else if s[i..].starts_with(" !") { i + 2 } else { 0 };
        if at > 0 {
            let mut k = at;
            while k < b.len() && (b[k].is_ascii_alphabetic() || matches!(b[k], b'_' | b'.')) {
                k += 1;
            }
            if k > at && s[k..].starts_with(" !") {
                if let Some(end) = digits(k + 2).or_else(|| s[k + 2..].starts_with("{}").then_some(k + 4)) {
                    i = end;
                    continue;
                }
            }
        }
        if b[i] == b'@' {
            let end = b[i + 1..].iter().position(|c| !is_name(*c)).map_or(b.len(), |e| i + 1 + e);
            let name = &s[i + 1..end];
            out.push('@');
            out.push_str(MATHS.iter().find(|m| m.0 == name).map_or(name, |m| m.1));
            i = end.max(i + 1);
            continue;
        }
        let c = s[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}
