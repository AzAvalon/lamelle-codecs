//! The benchmark: decoders against each other on sets of JPEG tiles (bench/README.md).
//!
//!   lamelle-codecs-bench run --corpus <name>=<dir> ... [--decoders a,b] [--external <id>=<command>]
//!                            [--rounds 7] [--reps 5] [--flags <text>] --out <dir>
//!   lamelle-codecs-bench time --decoder <id> --dir <dir> --reps <n>     (one measurement, in a child)
//!   lamelle-codecs-bench external <id> -reps <n> <files> | -fnv <files>  (an external decoder)
//!   lamelle-codecs-bench wide --corpus <name>=<dir> ... [--rounds 7] [--reps 5]
//!                             (images of more than 8 bits, against libjpeg-turbo: `wide.rs`)
//!
//! All files of a corpus are in memory. A measurement is a child process: two warm-up passes over
//! the corpus, then `reps` timed passes, the median kept, and the child's peak memory. The parent
//! runs `rounds` rounds, each decoder once per round, in turn, and keeps the median of the rounds.
//! Before timing, every decoder's pixels are compared with libjpeg-turbo's: lamelle-jpeg must be
//! byte-identical (a difference fails the run); the others' differences are recorded.
//!
//! An external decoder (`--external`: libjpeg-turbo's C library through a small C program, or
//! another build) is a command that takes `-reps <n> <files>`, prints `median_ms=<ms>` after two
//! warm-up passes, and with `-fnv <files>` prints the FNV-1a 64 of each file's RGB pixels (with
//! the offset 1469598103934665603, as those tools have it). `external` makes this binary one: on
//! WebAssembly (wasm32-wasip1, run by Node.js: `make bench-wasm`) it is the only subcommand. An
//! external's id is `<lib>@<variant>` or `<lib>`; `--scenario` names the rows' scenario.

#[cfg(not(target_family = "wasm"))]
use lamelle_codecs_bench::corpus::Tile;
use lamelle_codecs_bench::corpus::read_dir;
#[cfg(not(target_family = "wasm"))]
use lamelle_codecs_bench::decoders::Turbo;
use lamelle_codecs_bench::decoders::{Decode, Error, Format, Lamelle, Petunia, Zune};
use std::path::PathBuf;
#[cfg(not(target_family = "wasm"))]
use std::process::Command;
use std::process::ExitCode;
use std::time::Instant;

#[cfg(not(target_family = "wasm"))]
/// The decoders: id, library, variant, the `LAMELLE_JPEG_SIMD` cap of the child.
const DECODERS: [(&str, &str, &str, Option<&str>); 5] = [
    ("lamelle-jpeg", "lamelle-jpeg", "simd", None),
    (
        "lamelle-jpeg-scalar",
        "lamelle-jpeg",
        "scalar",
        Some("scalar"),
    ),
    ("libjpeg-turbo", "libjpeg-turbo", "plain", None),
    ("zune-jpeg", "zune-jpeg", "plain", None),
    ("petunia-jpeg", "petunia-jpeg", "plain", None),
];

fn decoder(id: &str) -> Result<Box<dyn Decode>, Error> {
    Ok(match id {
        "lamelle-jpeg" | "lamelle-jpeg-scalar" => Box::new(Lamelle::default()),
        #[cfg(not(target_family = "wasm"))]
        "libjpeg-turbo" => Box::new(Turbo::new()?),
        "zune-jpeg" => Box::new(Zune),
        "petunia-jpeg" => Box::new(Petunia),
        other => return Err(format!("unknown decoder {other}").into()),
    })
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|it| it == name)
        .and_then(|at| args.get(at + 1))
        .cloned()
}

#[cfg(not(target_family = "wasm"))]
fn args_of(args: &[String], name: &str) -> Vec<String> {
    args.windows(2)
        .filter(|it| it[0] == name)
        .map(|it| it[1].clone())
        .collect()
}

#[cfg(not(target_family = "wasm"))]
/// The RGB image of `tile`, rows packed.
fn rgb(decoder: &mut dyn Decode, tile: &Tile) -> Result<Vec<u8>, Error> {
    let (width, height) = decoder.size(&tile.data, 8)?;
    let mut out = vec![0; 3 * width * height];
    decoder.decode(&tile.data, Format::Rgb, 8, &mut out, 3 * width)?;
    Ok(out)
}

/// The peak resident memory of this process, in MiB (Linux).
fn peak_mib() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|it| it.starts_with("VmHWM:"))?;
    let kib: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024.0)
}

/// One measurement (the child): prints `median_ms min_ms peak_mib`.
fn time(args: &[String]) -> Result<(), Error> {
    let id = arg(args, "--decoder").ok_or("--decoder")?;
    let dir = PathBuf::from(arg(args, "--dir").ok_or("--dir")?);
    let reps: usize = arg(args, "--reps").unwrap_or_else(|| "5".into()).parse()?;
    let tiles = read_dir(&dir)?;
    let mut decoder = decoder(&id)?;
    let sizes = tiles
        .iter()
        .map(|it| decoder.size(&it.data, 8))
        .collect::<Result<Vec<_>, _>>()?;
    let largest = sizes.iter().map(|(w, h)| 3 * w * h).max().unwrap_or(0);
    let mut out = vec![0; largest];
    let mut pass = || -> Result<f64, Error> {
        let start = Instant::now();
        for (tile, &(width, _)) in tiles.iter().zip(&sizes) {
            decoder.decode(&tile.data, Format::Rgb, 8, &mut out, 3 * width)?;
        }
        std::hint::black_box(&out);
        Ok(start.elapsed().as_secs_f64() * 1e3)
    };
    pass()?;
    pass()?;
    let mut times = (0..reps).map(|_| pass()).collect::<Result<Vec<_>, _>>()?;
    times.sort_by(f64::total_cmp);
    let median = times.get(times.len() / 2).copied().unwrap_or(f64::NAN);
    let min = times.first().copied().unwrap_or(f64::NAN);
    println!("{median} {min} {}", peak_mib().unwrap_or(f64::NAN));
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
/// How a decoder's pixels compare with libjpeg-turbo's over a corpus.
fn parity(id: &str, tiles: &[Tile]) -> Result<String, Error> {
    let mut reference = Turbo::new()?;
    let mut ours = decoder(id)?;
    let (mut differ, mut worst, mut failed) = (0, 0, 0);
    for tile in tiles {
        let expected = rgb(&mut reference, tile)?;
        match rgb(ours.as_mut(), tile) {
            Ok(got) if got == expected => {}
            Ok(got) => {
                differ += 1;
                let max = got
                    .iter()
                    .zip(&expected)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                worst = worst.max(max);
            }
            Err(_) => failed += 1,
        }
    }
    Ok(match (differ, failed) {
        (0, 0) => "identical".into(),
        (0, _) => format!("{failed} of {} not decoded", tiles.len()),
        _ => format!(
            "{differ} of {} differ, by up to {worst} levels; {failed} not decoded",
            tiles.len()
        ),
    })
}

#[cfg(not(target_family = "wasm"))]
/// The files of `dir` that `read_dir` reads, in its order.
fn files_of(dir: &std::path::Path) -> Result<Vec<PathBuf>, Error> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|it| it.path()))
        .collect::<Result<_, _>>()?;
    paths.retain(|path| {
        path.extension()
            .is_some_and(|it| it.eq_ignore_ascii_case("jpg") || it.eq_ignore_ascii_case("jpeg"))
    });
    paths.sort();
    Ok(paths)
}

/// FNV-1a 64 as the external commands compute it: with the offset 1469598103934665603 (the
/// standard offset without its last digit, as the C tool of the earlier studies has it).
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(1_469_598_103_934_665_603, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

#[cfg(not(target_family = "wasm"))]
/// An external decoder's pixels (`-fnv`) against libjpeg-turbo's (the crate).
fn external_parity(command: &str, files: &[PathBuf], tiles: &[Tile]) -> Result<String, Error> {
    let output = Command::new(command).arg("-fnv").args(files).output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let theirs: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    if theirs.len() != tiles.len() {
        return Ok("not checked (no -fnv)".into());
    }
    let mut reference = Turbo::new()?;
    let mut differ = 0;
    for (tile, theirs) in tiles.iter().zip(theirs) {
        if format!("{:016x}", fnv1a64(&rgb(&mut reference, tile)?)) != theirs {
            differ += 1;
        }
    }
    Ok(match differ {
        0 => "identical".into(),
        _ => format!("{differ} of {} differ", tiles.len()),
    })
}

#[cfg(not(target_family = "wasm"))]
fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
}

#[cfg(not(target_family = "wasm"))]
fn run(args: &[String]) -> Result<bool, Error> {
    let out = PathBuf::from(arg(args, "--out").ok_or("--out")?);
    let rounds: usize = arg(args, "--rounds")
        .unwrap_or_else(|| "7".into())
        .parse()?;
    let reps = arg(args, "--reps").unwrap_or_else(|| "5".into());
    let wanted = arg(args, "--decoders");
    let decoders: Vec<_> = DECODERS
        .iter()
        .filter(|(id, ..)| {
            wanted
                .as_deref()
                .is_none_or(|it| it.split(',').any(|w| w == *id))
        })
        .collect();
    let corpora: Vec<(String, PathBuf)> = args_of(args, "--corpus")
        .into_iter()
        .map(|it| {
            let (name, dir) = it.split_once('=').ok_or("--corpus <name>=<dir>")?;
            Ok::<_, Error>((name.to_string(), PathBuf::from(dir)))
        })
        .collect::<Result<_, _>>()?;
    let externals: Vec<(String, String)> = args_of(args, "--external")
        .into_iter()
        .map(|it| {
            it.split_once('=')
                .map(|(id, cmd)| (id.to_string(), cmd.to_string()))
                .ok_or("--external <id>=<command>")
        })
        .collect::<Result<_, _>>()?;
    let me = std::env::current_exe()?;
    std::fs::create_dir_all(&out)?;

    // the scenario names the processor family: the pages show the runners' rows side by side
    let arch = std::env::consts::ARCH;
    let scenario = arg(args, "--scenario").unwrap_or_else(|| format!("rgb {arch}"));
    let mut rows = Vec::new();
    let mut identical = true;
    for (name, dir) in &corpora {
        let tiles = read_dir(dir)?;
        let mut turbo = Turbo::new()?;
        let mpix: f64 = tiles
            .iter()
            .map(|it| turbo.size(&it.data, 8).map(|(w, h)| (w * h) as f64))
            .sum::<Result<f64, _>>()?
            / 1e6;
        let mut checks = Vec::new();
        for (id, lib, ..) in &decoders {
            let check = parity(id, &tiles)?;
            if *lib == "lamelle-jpeg" && check != "identical" {
                identical = false;
            }
            eprintln!("{name}: {id}: {check}");
            checks.push(check);
        }
        let files = files_of(dir)?;
        let mut external_checks = Vec::new();
        for (id, command) in &externals {
            let check = external_parity(command, &files, &tiles)?;
            if id.split('@').next() == Some("lamelle-jpeg") && check != "identical" {
                identical = false;
            }
            eprintln!("{name}: {id}: {check}");
            external_checks.push(check);
        }
        let mut external_times = vec![Vec::new(); externals.len()];
        let mut times = vec![Vec::new(); decoders.len()];
        let mut peaks = vec![Vec::new(); decoders.len()];
        for round in 0..rounds {
            for (nth, (id, _, _, cap)) in decoders.iter().enumerate() {
                let mut child = Command::new(&me);
                child
                    .args(["time", "--decoder", id, "--reps", &reps, "--dir"])
                    .arg(dir);
                match cap {
                    Some(cap) => child.env("LAMELLE_JPEG_SIMD", cap),
                    None => child.env_remove("LAMELLE_JPEG_SIMD"),
                };
                let output = child.output()?;
                let text = String::from_utf8_lossy(&output.stdout);
                let fields: Vec<f64> = text
                    .split_whitespace()
                    .filter_map(|it| it.parse().ok())
                    .collect();
                match fields[..] {
                    [median, _, peak] if output.status.success() => {
                        times[nth].push(median);
                        peaks[nth].push(peak);
                    }
                    _ => eprintln!(
                        "{name}: {id}: round {round} failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ),
                }
            }
            for ((id, command), times) in externals.iter().zip(&mut external_times) {
                let output = Command::new(command)
                    .args(["-reps", &reps])
                    .args(&files)
                    .output()?;
                let text = String::from_utf8_lossy(&output.stdout);
                let ms = text
                    .split_whitespace()
                    .find_map(|it| it.strip_prefix("median_ms="))
                    .and_then(|it| it.parse().ok());
                match ms {
                    Some(ms) if output.status.success() => times.push(ms),
                    _ => eprintln!(
                        "{name}: {id}: round {round} failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ),
                }
            }
        }
        let turbo_ms = decoders
            .iter()
            .position(|(id, ..)| *id == "libjpeg-turbo")
            .map(|at| median(&mut times[at].clone()));
        for (((id, _), times), check) in externals
            .iter()
            .zip(&mut external_times)
            .zip(&external_checks)
        {
            if times.is_empty() {
                continue;
            }
            let rounds_ms = times.clone();
            let ms = median(times);
            let ratio = turbo_ms.map_or(f64::NAN, |turbo| turbo / ms);
            let (lib, variant) = id.split_once('@').unwrap_or((id, "plain"));
            rows.push(format!(
                r#"{{"lib":"{lib}","decoder":"{id}","slide":"{name}","scenario":"{scenario}","storage":"mem","variant":"{variant}","threads":1,"pass":"warm","status":"ok","tiles":{},"mpix":{mpix:.3},"corpus_ms":{ms:.3},"ms_per_tile":{:.4},"mpx_per_s":{:.1},"x_vs_libjpeg_turbo":{},"rss_peak_mib":null,"rounds_ms":[{}],"pixels":"{check}"}}"#,
                tiles.len(),
                ms / tiles.len() as f64,
                mpix / ms * 1e3,
                json_number(ratio),
                rounds_ms.iter().map(|it| format!("{it:.3}")).collect::<Vec<_>>().join(","),
            ));
        }
        for (nth, (id, lib, variant, _)) in decoders.iter().enumerate() {
            let rounds_ms = times[nth].clone();
            if rounds_ms.is_empty() {
                rows.push(format!(
                    r#"{{"lib":"{lib}","decoder":"{id}","slide":"{name}","scenario":"{scenario}","storage":"mem","variant":"{variant}","threads":1,"pass":"warm","status":"failed","pixels":"{}"}}"#,
                    checks[nth]
                ));
                continue;
            }
            let ms = median(&mut times[nth]);
            let peak = median(&mut peaks[nth]);
            let ratio = turbo_ms.map_or(f64::NAN, |turbo| turbo / ms);
            rows.push(format!(
                r#"{{"lib":"{lib}","decoder":"{id}","slide":"{name}","scenario":"{scenario}","storage":"mem","variant":"{variant}","threads":1,"pass":"warm","status":"ok","tiles":{},"mpix":{mpix:.3},"corpus_ms":{ms:.3},"ms_per_tile":{:.4},"mpx_per_s":{:.1},"x_vs_libjpeg_turbo":{},"rss_peak_mib":{},"rounds_ms":[{}],"pixels":"{}"}}"#,
                tiles.len(),
                ms / tiles.len() as f64,
                mpix / ms * 1e3,
                json_number(ratio),
                json_number(peak),
                rounds_ms.iter().map(|it| format!("{it:.3}")).collect::<Vec<_>>().join(","),
                checks[nth],
            ));
        }
    }
    let meta = format!(
        r#"{{"arch":"{}","os":"{}","cpu":"{}","rounds":{rounds},"reps":{reps},"flags":"{}"}}"#,
        std::env::consts::ARCH,
        std::env::consts::OS,
        cpu_model().replace('"', ""),
        arg(args, "--flags").unwrap_or_default().replace('"', ""),
    );
    let summary = format!(
        "{{\"meta\":{meta},\"rows\":[\n{}\n],\"verify\":[]}}\n",
        rows.join(",\n")
    );
    std::fs::write(out.join("summary.json"), summary)?;
    std::fs::write(out.join("results.jsonl"), rows.join("\n") + "\n")?;
    eprintln!("{}", out.join("summary.json").display());
    Ok(identical)
}

#[cfg(not(target_family = "wasm"))]
fn json_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value:.3}")
    } else {
        "null".into()
    }
}

#[cfg(not(target_family = "wasm"))]
fn cpu_model() -> String {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let line = info
        .lines()
        .find(|it| it.starts_with("model name") || it.starts_with("CPU part"));
    line.and_then(|it| it.split(':').nth(1))
        .map(str::trim)
        .unwrap_or("unknown")
        .to_string()
}

/// This binary as an external decoder: `<id> -reps <n> <files>` prints `median_ms=<ms>` after two
/// warm-up passes, `<id> -fnv <files>` the FNV-1a 64 of each file's RGB pixels.
fn external(args: &[String]) -> Result<(), Error> {
    let id = args
        .get(2)
        .ok_or("external <id> -reps <n> <files> | -fnv <files>")?;
    let mut decoder = decoder(id)?;
    let (reps, files): (Option<usize>, &[String]) = match args.get(3).map(String::as_str) {
        Some("-fnv") => (None, args.get(4..).unwrap_or_default()),
        Some("-reps") => (
            Some(args.get(4).ok_or("-reps <n>")?.parse()?),
            args.get(5..).unwrap_or_default(),
        ),
        _ => return Err("external <id> -reps <n> <files> | -fnv <files>".into()),
    };
    let tiles = files
        .iter()
        .map(std::fs::read)
        .collect::<Result<Vec<_>, _>>()?;
    let Some(reps) = reps else {
        for (data, name) in tiles.iter().zip(files) {
            let (width, height) = decoder.size(data, 8)?;
            let mut out = vec![0; 3 * width * height];
            let hash = match decoder.decode(data, Format::Rgb, 8, &mut out, 3 * width) {
                Ok(()) => format!("{:016x}", fnv1a64(&out)),
                Err(_) => "failed".into(),
            };
            println!("{hash} {name}");
        }
        return Ok(());
    };
    let sizes = tiles
        .iter()
        .map(|it| decoder.size(it, 8))
        .collect::<Result<Vec<_>, _>>()?;
    let largest = sizes.iter().map(|(w, h)| 3 * w * h).max().unwrap_or(0);
    let mut out = vec![0; largest];
    let mut pass = || -> Result<f64, Error> {
        let start = Instant::now();
        for (data, &(width, _)) in tiles.iter().zip(&sizes) {
            decoder.decode(data, Format::Rgb, 8, &mut out, 3 * width)?;
        }
        std::hint::black_box(&out);
        Ok(start.elapsed().as_secs_f64() * 1e3)
    };
    pass()?;
    pass()?;
    let mut times = (0..reps).map(|_| pass()).collect::<Result<Vec<_>, _>>()?;
    times.sort_by(f64::total_cmp);
    let median = times.get(times.len() / 2).copied().unwrap_or(f64::NAN);
    println!("median_ms={median}");
    Ok(())
}

/// The rows of `wide.rs`, one line of JSON each, on stdout.
#[cfg(not(target_family = "wasm"))]
fn wide(args: &[String]) -> Result<(), Error> {
    let rounds: usize = arg(args, "--rounds")
        .unwrap_or_else(|| "7".into())
        .parse()?;
    let reps: usize = arg(args, "--reps").unwrap_or_else(|| "5".into()).parse()?;
    for corpus in args_of(args, "--corpus") {
        let (name, dir) = corpus.split_once('=').ok_or("--corpus <name>=<dir>")?;
        let (mut times, mpix, tiles) = lamelle_codecs_bench::wide::run(dir.as_ref(), rounds, reps)?;
        let turbo_ms = median(&mut times[1].clone());
        for (id, times) in lamelle_codecs_bench::wide::DECODERS.iter().zip(&mut times) {
            let rounds_ms = times
                .iter()
                .map(|it| format!("{it:.3}"))
                .collect::<Vec<_>>();
            let ms = median(times);
            println!(
                r#"{{"lib":"{id}","decoder":"{id}","slide":"{name}","scenario":"rgb16","tiles":{tiles},"mpix":{mpix:.3},"corpus_ms":{ms:.3},"mpx_per_s":{:.1},"x_vs_libjpeg_turbo":{:.3},"rounds_ms":[{}],"pixels":"identical"}}"#,
                mpix / ms * 1e3,
                turbo_ms / ms,
                rounds_ms.join(",")
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("time") => time(&args).map(|()| true),
        Some("external") => external(&args).map(|()| true),
        #[cfg(not(target_family = "wasm"))]
        Some("run") => run(&args),
        #[cfg(not(target_family = "wasm"))]
        Some("wide") => wide(&args).map(|()| true),
        _ => Err("usage: lamelle-codecs-bench run|time ... (see bench/README.md)".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("lamelle-jpeg's pixels differ from libjpeg-turbo's: failed");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
