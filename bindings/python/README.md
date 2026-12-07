Optional native Python API for the same Rust importers and exporters as the desktop
suite. The desktop application does not need Python.

From this directory, in a Python virtual environment:

```bash
python -m pip install maturin
maturin develop --release
```

```python
from scientific_imc import ImcFile

measurement = ImcFile("measurement.raw")
channels = measurement.get_channels(include_data=True)
print(channels[0]["yname"], max(channels[0]["ydata"]))
measurement.print_channels("channels", delimiter=";")
measurement.export("measurement.parquet")
```

`submit_file`, `get_channels`, `print_channel`, `print_channels` and `print_table`
cover the IMCtermite-style API. `imctermite` is an alias for `ImcFile`; its channel
IDs are channel names from this suite. Tables use their suggested time-column
configuration. CSV exports retain one X column per channel, including different
sampling rates, and use standard quoting. Python sample lists retain NaN/Inf;
`exact_counts` contains Python integers without a float conversion.

Source implementation and bindings are Rust. Build this independent package
separately; the main application has no PyO3 runtime dependency. The native build
uses the platform requirements documented by the root project and
[PyO3](https://pyo3.rs/v0.27.2/).
