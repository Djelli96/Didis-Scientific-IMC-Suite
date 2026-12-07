//! Batch conversion without starting the GUI.
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, bail, ensure};
use scientific_suite::{
    data::Dataset,
    io::{
        self, Loaded,
        export::{self, ExportOptions},
    },
};

const HELP: &str = "imc_convert INPUT... [options]

Convert FAMOS/IMC3, tables, JSON and HDF5 measurements using the suite's importers.

  --output DIR          Output directory (default: converted)
  --format FORMAT       csv, tsv, json, raw, h5, parquet or xlsx (default: csv)
  --recursive           Search input directories recursively (no symlinks)
  --pattern GLOB        Filename filter, e.g. '*.raw' or 'measurement?.dat'
  --combine             Combine input datasets into one output dataset
  --per-channel         Write a separate file for each channel
  --delimiter CHAR      CSV/TXT delimiter; use tab or \\t for a tab
  --absolute-time       Export time columns as ISO 8601 UTC (requires triggers)
  --zero-x-offset       Subtract each channel's first X coordinate in text output
  --list                Print metadata JSON without sample arrays; do not export
  --overwrite           Replace existing output files (never replace input files)
  -h, --help            Show help

Each text channel has its own X column. No resampling is performed. Missing
samples use empty text cells and JSON null. JSON/HDF5/Parquet retain the model.";

#[derive(Default)]
struct Args {
    inputs: Vec<PathBuf>,
    output: PathBuf,
    format: String,
    recursive: bool,
    pattern: Option<String>,
    combine: bool,
    per_channel: bool,
    list: bool,
    overwrite: bool,
    options: ExportOptions,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match parse_args(&args).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("imc_convert: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(args: &[String]) -> Result<Args> {
    let mut result = Args {
        output: "converted".into(),
        format: "csv".into(),
        ..Default::default()
    };
    let mut i = 0;
    let mut positional = false;
    while i < args.len() {
        let value = &args[i];
        let mut next = || -> Result<&str> {
            i += 1;
            args.get(i).map(String::as_str).with_context(|| format!("{value} requires a value"))
        };
        if positional {
            result.inputs.push(value.into());
        } else {
            match value.as_str() {
                "--" => positional = true,
                "--output" | "-o" => result.output = next()?.into(),
                "--format" | "-f" => result.format = next()?.to_ascii_lowercase(),
                "--pattern" => result.pattern = Some(next()?.into()),
                "--recursive" | "-r" => result.recursive = true,
                "--combine" => result.combine = true,
                "--per-channel" => result.per_channel = true,
                "--list" => result.list = true,
                "--overwrite" => result.overwrite = true,
                "--absolute-time" => result.options.absolute_time = true,
                "--zero-x-offset" => result.options.zero_x_offset = true,
                "--delimiter" => {
                    let delimiter = next()?;
                    result.options.delimiter = match delimiter {
                        "tab" | "\\t" => '\t',
                        _ => {
                            ensure!(delimiter.chars().count() == 1, "Delimiter must be one character");
                            delimiter.chars().next().unwrap()
                        }
                    };
                }
                _ if value.starts_with('-') => bail!("Unknown option {value}; use --help"),
                _ => result.inputs.push(value.into()),
            }
        }
        i += 1;
    }
    ensure!(!result.inputs.is_empty(), "No inputs supplied; use --help");
    ensure!(
        result.list || !(result.options.absolute_time && result.options.zero_x_offset),
        "--absolute-time cannot be combined with --zero-x-offset"
    );
    ensure!(
        matches!(
            result.format.as_str(),
            "csv" | "tsv" | "txt" | "json" | "raw" | "dat" | "h5" | "hdf5" | "parquet" | "xlsx"
        ),
        "Unsupported format '{}'",
        result.format
    );
    ensure!(
        !result.options.absolute_time || matches!(result.format.as_str(), "csv" | "tsv" | "txt") || result.list,
        "--absolute-time applies to CSV/TSV/TXT output"
    );
    ensure!(
        !result.options.zero_x_offset || matches!(result.format.as_str(), "csv" | "tsv" | "txt") || result.list,
        "--zero-x-offset applies to CSV/TSV/TXT output"
    );
    Ok(result)
}

fn run(args: Args) -> Result<()> {
    let mut paths = BTreeSet::new();
    for path in &args.inputs {
        collect_inputs(path, &args, &mut paths, true)?;
    }
    ensure!(!paths.is_empty(), "No matching input files found");
    let mut datasets = Vec::new();
    let mut errors = Vec::new();
    for path in &paths {
        match load_dataset(path) {
            Ok(ds) => datasets.push(ds),
            Err(error) => {
                let message = format!("{}: {error:#}", path.display());
                eprintln!("{message}");
                errors.push(message);
            }
        }
    }
    if args.list {
        let listings: Vec<_> = datasets.iter().map(export::metadata_json).collect();
        println!("{}", serde_json::to_string_pretty(&listings)?);
    } else if !datasets.is_empty() {
        fs::create_dir_all(&args.output)?;
        if args.combine {
            datasets = vec![export::combine_datasets(&datasets)?];
        }
        let mut destinations = BTreeSet::new();
        for dataset in datasets {
            let stem = if args.combine {
                "combined".into()
            } else {
                safe_name(dataset.source.file_stem().and_then(|s| s.to_str()).unwrap_or("measurement"))
            };
            let output_datasets: Vec<_> = if args.per_channel {
                dataset
                    .channels
                    .iter()
                    .map(|channel| {
                        let mut ds = dataset.clone();
                        ds.channels = vec![channel.clone()];
                        (format!("{stem}_{}", safe_name(&channel.name)), ds)
                    })
                    .collect()
            } else {
                vec![(stem, dataset)]
            };
            for (name, dataset) in output_datasets {
                let mut sequence = 1;
                let output = loop {
                    let suffix = if sequence == 1 { String::new() } else { format!("_{sequence}") };
                    let candidate = args.output.join(format!("{name}{suffix}.{}", args.format));
                    if destinations.insert(candidate.clone()) {
                        break candidate;
                    }
                    sequence += 1;
                };
                match save(&dataset, &output, &args, &paths) {
                    Ok(()) => eprintln!("{}: {} channels → {}", dataset.source.display(), dataset.channels.len(), output.display()),
                    Err(error) => {
                        let message = format!("{}: {error:#}", output.display());
                        eprintln!("{message}");
                        errors.push(message);
                    }
                }
            }
        }
    }
    ensure!(errors.is_empty(), "{} file(s) failed", errors.len());
    Ok(())
}

fn load_dataset(path: &Path) -> Result<Dataset> {
    match io::load(path)? {
        Loaded::Dataset(ds, _) => Ok(ds),
        Loaded::Table(table) => table.to_dataset(&table.suggest_config()),
    }
}

fn collect_inputs(path: &Path, args: &Args, output: &mut BTreeSet<PathBuf>, explicit: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("Input does not exist: {}", path.display()))?;
    ensure!(
        !explicit || !meta.file_type().is_symlink(),
        "Symlink inputs are not followed: {}",
        path.display()
    );
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        if !explicit
            && fs::canonicalize(&args.output)
                .ok()
                .is_some_and(|output_dir| fs::canonicalize(path).ok().is_some_and(|input_dir| input_dir == output_dir))
        {
            return Ok(());
        }
        let mut entries = fs::read_dir(path)?.map(|e| e.map(|e| e.path())).collect::<std::io::Result<Vec<_>>>()?;
        entries.sort();
        for entry in entries {
            if entry.is_dir() && !args.recursive {
                continue;
            }
            collect_inputs(&entry, args, output, false)?;
        }
    } else if meta.is_file() {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let matches = args
            .pattern
            .as_deref()
            .map(|pattern| wildcard(pattern, name))
            .unwrap_or_else(|| explicit || known_extension(path));
        if matches {
            output.insert(fs::canonicalize(path)?);
        }
    }
    Ok(())
}

fn known_extension(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "raw" | "dat" | "imc" | "imc3" | "csv" | "tsv" | "txt" | "asc" | "json" | "h5" | "hdf5" | "parquet" | "xlsx" | "xlsm" | "xls" | "xlsb" | "ods"
        )
    })
}

fn wildcard(pattern: &str, name: &str) -> bool {
    let pattern: Vec<_> = pattern.chars().collect();
    let name: Vec<_> = name.chars().collect();
    let (mut p, mut n, mut star, mut backtrack) = (0, 0, None, 0);
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            p += 1;
            backtrack = n;
        } else if let Some(position) = star {
            backtrack += 1;
            n = backtrack;
            p = position + 1;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn safe_name(name: &str) -> String {
    let name: String = name
        .chars()
        .take(100)
        .map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' })
        .collect();
    let name = name.trim_matches('.');
    if name.is_empty() { "measurement".into() } else { name.into() }
}

fn save(ds: &Dataset, path: &Path, args: &Args, inputs: &BTreeSet<PathBuf>) -> Result<()> {
    // Canonicalize the parent even for new files, so `..` and symlink directories
    // cannot make an output filename alias an input path.
    let absolute = fs::canonicalize(path.parent().unwrap_or(Path::new(".")))?.join(path.file_name().context("Output has no filename")?);
    let existing = path.exists().then(|| fs::canonicalize(path)).transpose()?;
    ensure!(
        !inputs.contains(&absolute) && existing.as_ref().is_none_or(|p| !inputs.contains(p)),
        "Refusing to overwrite an input file"
    );
    if !args.overwrite {
        // Reserve the filename atomically before any writer opens it.
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .with_context(|| format!("Output already exists or cannot be created (use --overwrite to replace): {}", path.display()))?;
    }
    let result = export::write_dataset(ds, path, &args.options);
    if result.is_err() && !args.overwrite {
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wildcard_matches_unicode_and_backtracking() {
        assert!(wildcard("*.raw", "Messung.raw"));
        assert!(wildcard("ü?*.dat", "über.dat"));
        assert!(!wildcard("a?.raw", "abc.raw"));
        assert!(!wildcard("*.raw", "measure.dat"));
    }
    #[test]
    fn options_are_strict() {
        assert!(parse_args(&["file.raw".into(), "--delimter".into()]).is_err());
        assert!(parse_args(&["file.raw".into(), "--format".into(), "exe".into()]).is_err());
        assert!(parse_args(&["file.raw".into(), "--delimiter".into(), "::".into()]).is_err());
    }
}
