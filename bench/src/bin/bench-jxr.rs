//! The JPEG XR benchmark: lamelle-jxr against jxr, petunia-jpeg-xr, openreadout-jpegxr and
//! jxrlib (an external C program, bench/jxrlib/), at full size and at 1/4 and 1/16.
//!
//!   bench-jxr run --corpus <name>=<dir> ... [--external <id>=<command>] [--rounds 9] [--reps 5]
//!                 [--scales 1,4,16] [--flags <text>] --out <dir>
//!   bench-jxr time --decoder <id> --dir <dir> --scale <s> --reps <n>   (one measurement, a child)
//!
//! Every file of a corpus is in memory. A measurement is a child process, with
//! `RAYON_NUM_THREADS=1` (jxr's pool on one thread): two warm-up passes, then `reps` timed passes,
//! the median kept, and the child's peak memory. The parent runs `rounds` rounds, each decoder once
//! per round, the order rotating, and keeps the median of the rounds.
//!
//! Before timing, each decoder's pixels are compared with jxr's (the reference here: byte-exact
//! with jxrlib at full size on the corpora, and lamelle-jxr's reduced scales are jxr's):
//! lamelle-jxr must be byte-identical at every scale, or the run fails; the others' differences
//! are recorded. An external decoder takes `-reps <n> [-scale <s>] <files>` and prints
//! `median_ms=<ms>`, and `-fnv [-scale <s>] <files>` prints the FNV-1a 64 of each file's pixels,
//! which are compared with jxr's (full size: must match for lamelle-jxr's sake too).

#[cfg(target_family = "wasm")]
fn main() {}

#[cfg(not(target_family = "wasm"))]
fn main() -> std::process::ExitCode {
    native::main()
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use lamelle_codecs_bench::decoders::Error;
    use lamelle_codecs_bench::jxr::{DECODERS, Scale, decoder, scales};
    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitCode};
    use std::time::Instant;

    fn arg(args: &[String], name: &str) -> Option<String> {
        args.iter()
            .position(|it| it == name)
            .and_then(|at| args.get(at + 1))
            .cloned()
    }

    fn args_of(args: &[String], name: &str) -> Vec<String> {
        args.windows(2)
            .filter(|pair| pair[0] == name)
            .map(|pair| pair[1].clone())
            .collect()
    }

    fn pairs(args: &[String], name: &str) -> Result<Vec<(String, String)>, Error> {
        args_of(args, name)
            .into_iter()
            .map(|it| {
                it.split_once('=')
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .ok_or_else(|| format!("{name} {it}: <name>=<value>").into())
            })
            .collect()
    }

    /// The `.jxr` files of `dir`, sorted.
    fn files(dir: &Path) -> Result<Vec<PathBuf>, Error> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .map(|it| it.map(|entry| entry.path()))
            .collect::<Result<_, _>>()?;
        files.retain(|it| it.extension().is_some_and(|ext| ext == "jxr"));
        files.sort();
        if files.is_empty() {
            return Err(format!("no .jxr file in {}", dir.display()).into());
        }
        Ok(files)
    }

    fn read(files: &[PathBuf]) -> Result<Vec<Vec<u8>>, Error> {
        Ok(files.iter().map(std::fs::read).collect::<Result<_, _>>()?)
    }

    /// The largest resident set of this process, in MiB.
    fn peak_mib() -> Option<f64> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|it| it.starts_with("VmHWM:"))?;
        let kib: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kib / 1024.0)
    }

    fn median(values: &mut [f64]) -> f64 {
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
    }

    fn fnv1a64(bytes: &[u8]) -> u64 {
        bytes.iter().fold(1_469_598_103_934_665_603, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    fn scale_of(args: &[String]) -> Result<Scale, Error> {
        let name = arg(args, "--scale").unwrap_or_else(|| "1".into());
        Scale::named(&name).ok_or_else(|| format!("--scale {name}").into())
    }

    /// One measurement: prints `<median ms> <min ms> <peak MiB>` for a pass over the corpus.
    fn time(args: &[String]) -> Result<(), Error> {
        let id = arg(args, "--decoder").ok_or("--decoder")?;
        let dir = PathBuf::from(arg(args, "--dir").ok_or("--dir")?);
        let reps: usize = arg(args, "--reps").unwrap_or_else(|| "5".into()).parse()?;
        let scale = scale_of(args)?;
        let all = read(&files(&dir)?)?;
        let mut decoder = decoder(&id)?;
        let mut out = Vec::new();
        // the files this decoder decodes: the others are counted, not timed
        let data: Vec<&Vec<u8>> = all
            .iter()
            .filter(|file| decoder.decode(file, scale, &mut out).is_ok())
            .collect();
        let mut pass = || -> Result<f64, Error> {
            let start = Instant::now();
            for file in &data {
                decoder.decode(file, scale, &mut out)?;
                std::hint::black_box(&out);
            }
            Ok(start.elapsed().as_secs_f64() * 1e3)
        };
        pass()?;
        pass()?;
        let mut times = (0..reps).map(|_| pass()).collect::<Result<Vec<_>, _>>()?;
        let min = times.iter().copied().fold(f64::INFINITY, f64::min);
        println!(
            "{} {min} {} {}",
            median(&mut times),
            peak_mib().unwrap_or(f64::NAN),
            data.len()
        );
        Ok(())
    }

    /// How `id`'s pixels compare with `reference`'s: `same`, or the files that differ and the largest
    /// difference of a sample.
    fn parity(
        id: &str,
        data: &[Vec<u8>],
        reference: &[Vec<u8>],
        scale: Scale,
    ) -> Result<String, Error> {
        let mut decoder = decoder(id)?;
        let (mut differ, mut largest, mut failed) = (0, 0_i64, 0);
        let mut out = Vec::new();
        for (file, expected) in data.iter().zip(reference) {
            if decoder.decode(file, scale, &mut out).is_err() {
                failed += 1;
                continue;
            }
            if out != *expected {
                differ += 1;
                largest = largest.max(
                    out.iter()
                        .zip(expected)
                        .map(|(&a, &b)| (i64::from(a) - i64::from(b)).abs())
                        .max()
                        .unwrap_or(i64::MAX),
                );
            }
        }
        Ok(if differ == 0 && failed == 0 {
            "same".into()
        } else {
            format!("{differ} differ (max byte diff {largest}), {failed} refused")
        })
    }

    fn run(args: &[String]) -> Result<bool, Error> {
        let out = PathBuf::from(arg(args, "--out").ok_or("--out")?);
        let rounds: usize = arg(args, "--rounds")
            .unwrap_or_else(|| "9".into())
            .parse()?;
        let reps = arg(args, "--reps").unwrap_or_else(|| "5".into());
        let scale_names = arg(args, "--scales").unwrap_or_else(|| "1,4,16".into());
        let scales_run = scale_names
            .split(',')
            .map(|it| Scale::named(it).ok_or_else(|| Error::from(format!("--scales {it}"))))
            .collect::<Result<Vec<_>, _>>()?;
        let corpora = pairs(args, "--corpus")?;
        let externals = pairs(args, "--external")?;
        let flags = arg(args, "--flags").unwrap_or_default();
        std::fs::create_dir_all(&out)?;
        let exe = std::env::current_exe()?;
        let mut ok = true;
        let mut cells =
            String::from("corpus\tfiles\tdecoder\tscale\tmedian_ms\tmin_ms\tpeak_mib\tparity\n");
        let mut table = format!(
            "# JPEG XR, {}\n\n{flags}\n\n| corpus | scale | decoder | ms | × jxr | parity |\n|---|---|---|---|---|---|\n",
            cpu_model()
        );
        for (name, dir) in &corpora {
            let all = files(Path::new(dir))?;
            for &scale in &scales_run {
                // The files jxr decodes at this scale (reduced scales need the frequency mode).
                let (mut list, mut data, mut reference) = (Vec::new(), Vec::new(), Vec::new());
                let mut jxr = decoder("jxr")?;
                for path in &all {
                    let file = std::fs::read(path)?;
                    let mut pixels = Vec::new();
                    if jxr.decode(&file, scale, &mut pixels).is_ok() {
                        list.push(path.clone());
                        data.push(file);
                        reference.push(pixels);
                    }
                }
                if data.is_empty() {
                    continue;
                }
                let dir = &stage(&out, name, scale, &list)?;
                let mut ids: Vec<(String, Option<&str>, Option<String>)> = DECODERS
                    .iter()
                    .filter(|(id, _)| scale == Scale::Full || scales(id))
                    .map(|&(id, cap)| (id.to_string(), cap, None))
                    .collect();
                ids.extend(
                    externals
                        .iter()
                        .map(|(id, cmd)| (id.clone(), None, Some(cmd.clone()))),
                );
                let mut parities = Vec::new();
                for (id, _, command) in &ids {
                    let parity = match command {
                        None => parity(id, &data, &reference, scale)?,
                        Some(command) => external_parity(command, &list, &reference, scale)?,
                    };
                    if id.starts_with("lamelle-jxr") && parity != "same" {
                        eprintln!("{name} {} {id}: {parity}", scale.name());
                        ok = false;
                    }
                    parities.push(parity);
                }
                let mut times = vec![Vec::new(); ids.len()];
                let mut peaks = vec![0.0_f64; ids.len()];
                let mut mins = vec![f64::INFINITY; ids.len()];
                for round in 0..rounds {
                    for k in 0..ids.len() {
                        let at = (round + k) % ids.len();
                        let (id, cap, command) = &ids[at];
                        let line = match command {
                            None => {
                                let mut child = Command::new(&exe);
                                child
                                    .args(["time", "--decoder", id, "--reps", &reps, "--dir", dir])
                                    .args([
                                        "--scale",
                                        match scale {
                                            Scale::Full => "1",
                                            Scale::Quarter => "4",
                                            Scale::Sixteenth => "16",
                                        },
                                    ])
                                    .env("RAYON_NUM_THREADS", "1");
                                match cap {
                                    Some(cap) => child.env("LAMELLE_JXR_SIMD", cap),
                                    None => child.env_remove("LAMELLE_JXR_SIMD"),
                                };
                                let output = child.output()?;
                                if !output.status.success() {
                                    return Err(format!(
                                        "{id}: {}",
                                        String::from_utf8_lossy(&output.stderr)
                                    )
                                    .into());
                                }
                                String::from_utf8(output.stdout)?
                            }
                            Some(command) => external_time(command, &list, &reps, scale)?,
                        };
                        let mut values = line
                            .split_whitespace()
                            .map(|it| it.parse::<f64>().unwrap_or(f64::NAN));
                        // a pass over the files the decoder decodes: per file
                        let ms = values.next().unwrap_or(f64::NAN);
                        let min = values.next().unwrap_or(f64::NAN);
                        peaks[at] = peaks[at].max(values.next().unwrap_or(f64::NAN));
                        // none decoded: no time
                        let count = values.next().unwrap_or(f64::NAN);
                        let count = if count > 0.0 { count } else { f64::NAN };
                        mins[at] = mins[at].min(min / count);
                        times[at].push(ms / count);
                    }
                }
                let medians: Vec<f64> = times.iter_mut().map(|it| median(it)).collect();
                let jxr_ms = ids
                    .iter()
                    .position(|(id, ..)| id == "jxr")
                    .map_or(f64::NAN, |at| medians[at]);
                for (at, (id, ..)) in ids.iter().enumerate() {
                    let per_file = medians[at];
                    writeln!(
                        cells,
                        "{name}\t{}\t{id}\t{}\t{:.4}\t{:.4}\t{:.1}\t{}",
                        data.len(),
                        scale.name(),
                        per_file,
                        mins[at],
                        peaks[at],
                        parities[at]
                    )?;
                    writeln!(
                        table,
                        "| {name} ({}) | {} | {id} | {per_file:.2} | {:.2} | {} |",
                        data.len(),
                        scale.name(),
                        jxr_ms / medians[at],
                        parities[at]
                    )?;
                }
            }
        }
        std::fs::write(out.join("cells.tsv"), cells)?;
        std::fs::write(out.join("results.md"), &table)?;
        print!("{table}");
        Ok(ok)
    }

    /// A directory of links to the files `list` (those a scale decodes), for the children.
    fn stage(out: &Path, name: &str, scale: Scale, list: &[PathBuf]) -> Result<String, Error> {
        let dir = out
            .join("staged")
            .join(format!("{name}-{}", scale_arg(scale)));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        for path in list {
            let file = path.file_name().ok_or("file name")?;
            std::os::unix::fs::symlink(std::fs::canonicalize(path)?, dir.join(file))?;
        }
        Ok(dir.to_string_lossy().into_owned())
    }

    fn external_time(
        command: &str,
        files: &[PathBuf],
        reps: &str,
        scale: Scale,
    ) -> Result<String, Error> {
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("{command} \"$@\""))
            .arg("external")
            .args(["-reps", reps, "-scale", scale_arg(scale)])
            .args(files)
            .output()?;
        let text = String::from_utf8(output.stdout)?;
        let ms = text
            .lines()
            .find_map(|it| it.strip_prefix("median_ms="))
            .ok_or_else(|| format!("{command}: no median_ms in {text}"))?;
        Ok(format!("{ms} {ms} NaN {}", files.len()))
    }

    fn scale_arg(scale: Scale) -> &'static str {
        match scale {
            Scale::Full => "1",
            Scale::Quarter => "4",
            Scale::Sixteenth => "16",
        }
    }

    fn external_parity(
        command: &str,
        files: &[PathBuf],
        reference: &[Vec<u8>],
        scale: Scale,
    ) -> Result<String, Error> {
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("{command} \"$@\""))
            .arg("external")
            .args(["-fnv", "-scale", scale_arg(scale)])
            .args(files)
            .output()?;
        let text = String::from_utf8(output.stdout)?;
        let hashes: Vec<&str> = text.lines().collect();
        let differ = reference
            .iter()
            .zip(&hashes)
            .filter(|(pixels, hash)| format!("{:016x}", fnv1a64(pixels)) != hash.trim())
            .count()
            + reference.len().saturating_sub(hashes.len());
        Ok(if differ == 0 {
            "same".into()
        } else {
            format!("{differ} differ from jxr")
        })
    }

    fn cpu_model() -> String {
        let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        info.lines()
            .find(|it| it.starts_with("model name") || it.starts_with("CPU part"))
            .and_then(|it| it.split(':').nth(1))
            .map_or_else(|| "unknown".into(), |it| it.trim().to_string())
    }

    pub fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().collect();
        let result = match args.get(1).map(String::as_str) {
            Some("run") => run(&args).map(|ok| {
                if ok {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }),
            Some("time") => time(&args).map(|()| ExitCode::SUCCESS),
            _ => Err("usage: bench-jxr run|time (see the source)".into()),
        };
        result.unwrap_or_else(|error| {
            eprintln!("bench-jxr: {error}");
            ExitCode::FAILURE
        })
    }
}
