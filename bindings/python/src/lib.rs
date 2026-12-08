//! Optional Python extension. The desktop application has no Python dependency.
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

use pyo3::{
    exceptions::{PyIOError, PyValueError},
    prelude::*,
    types::{PyDict, PyList, PyModule},
};
use scientific_suite::{
    data::Dataset,
    io::{
        self, Loaded,
        export::{self, ExportOptions},
    },
};

#[pyclass(module = "scientific_imc")]
struct ImcFile {
    dataset: Dataset,
}

fn io_error(error: impl std::fmt::Display) -> PyErr {
    PyIOError::new_err(error.to_string())
}

fn load(path: &str) -> PyResult<Dataset> {
    match io::load(Path::new(path)).map_err(io_error)? {
        Loaded::Dataset(ds, _) => Ok(ds),
        Loaded::Table(table) => table.to_dataset(&table.suggest_config()).map_err(io_error),
    }
}

#[pymethods]
impl ImcFile {
    #[new]
    fn new(path: &str) -> PyResult<Self> {
        Ok(Self { dataset: load(path)? })
    }

    fn submit_file(&mut self, path: &str) -> PyResult<()> {
        self.dataset = load(path)?;
        Ok(())
    }

    /// Python dictionaries retain non-finite floats and exact integer counts.
    #[pyo3(signature = (include_data=false))]
    fn get_channels(&self, py: Python<'_>, include_data: bool) -> PyResult<Py<PyAny>> {
        let result = PyList::empty(py);
        let metadata = export::metadata_json(&self.dataset);
        for (i, channel) in self.dataset.channels.iter().enumerate() {
            let item = PyDict::new(py);
            item.set_item("uuid", &channel.name)?;
            item.set_item("name", &channel.name)?;
            item.set_item("yname", &channel.name)?;
            item.set_item("yunit", &channel.unit)?;
            item.set_item("xname", if channel.x_is_time { "Time" } else { "X" })?;
            item.set_item("xunit", &channel.x_unit)?;
            item.set_item("comment", &channel.comment)?;
            item.set_item("samples", channel.len())?;
            item.set_item("sample_rate_hz", channel.sample_rate())?;
            let json = serde_json::to_string(&metadata["channels"][i]).map_err(io_error)?;
            item.set_item("metadata", py.import("json")?.getattr("loads")?.call1((json,))?)?;
            if include_data {
                item.set_item("xdata", channel.x_values())?;
                item.set_item("ydata", channel.values.clone())?;
                if let Some(component) = &channel.metadata.complex {
                    item.set_item("complex_data", component.values.clone())?;
                }
                if let Some(exact) = &channel.metadata.exact_integers {
                    match exact {
                        scientific_suite::data::ExactIntegers::Signed(v) => item.set_item("exact_counts", v.clone())?,
                        scientific_suite::data::ExactIntegers::Unsigned(v) => item.set_item("exact_counts", v.clone())?,
                    }
                }
            }
            result.append(item)?;
        }
        Ok(result.into_any().unbind())
    }

    #[pyo3(signature = (channel, outputfile, delimiter=','))]
    fn print_channel(&self, channel: &str, outputfile: &str, delimiter: char) -> PyResult<()> {
        let selected = self
            .dataset
            .find(channel)
            .ok_or_else(|| PyValueError::new_err(format!("Unknown channel '{channel}'")))?;
        let mut dataset = self.dataset.clone();
        dataset.channels = vec![selected.clone()];
        write_text(&dataset, Path::new(outputfile), delimiter)
    }

    #[pyo3(signature = (outputdir, delimiter=','))]
    fn print_channels(&self, outputdir: &str, delimiter: char) -> PyResult<()> {
        fs::create_dir_all(outputdir).map_err(io_error)?;
        for (index, channel) in self.dataset.channels.iter().enumerate() {
            // Index prefix makes sanitized duplicate names distinct on every platform.
            let name: String = channel
                .name
                .chars()
                .take(100)
                .map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-') { c } else { '_' })
                .collect();
            let path = Path::new(outputdir).join(format!("{:03}_{name}.csv", index + 1));
            let mut selected = self.dataset.clone();
            selected.channels = vec![channel.clone()];
            write_text(&selected, &path, delimiter)?;
        }
        Ok(())
    }

    fn print_table(&self, outputfile: &str) -> PyResult<()> {
        write_text(&self.dataset, Path::new(outputfile), '\t')
    }

    /// Write any suite export format, chosen by filename extension.
    fn export(&self, outputfile: &str) -> PyResult<()> {
        let output = Path::new(outputfile);
        export::ensure_output_is_not_source(&self.dataset.source, output).map_err(io_error)?;
        export::write_dataset(&self.dataset, output, &ExportOptions::default()).map_err(io_error)
    }
}

fn write_text(dataset: &Dataset, path: &Path, delimiter: char) -> PyResult<()> {
    export::ensure_output_is_not_source(&dataset.source, path).map_err(io_error)?;
    io::write_atomic(path, |temp| {
        let mut output = BufWriter::new(File::create(temp)?);
        export::write_delimited(
            dataset,
            &mut output,
            &ExportOptions {
                delimiter,
                ..Default::default()
            },
        )?;
        Ok(output.flush()?)
    })
    .map_err(io_error)
}

#[pymodule]
fn scientific_imc(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<ImcFile>()?;
    module.add("imctermite", module.getattr("ImcFile")?)?;
    Ok(())
}
