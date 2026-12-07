#!/usr/bin/env python3
"""Run CMake with the static HDF5 cross-build configuration fix."""
import os
from pathlib import Path
import shutil
import sys

cmake = shutil.which("cmake")
if cmake is None:
    sys.exit("CMake is required for the Windows HDF5 build")
arguments = sys.argv[1:]
if "-DHDF5_NO_PACKAGES=ON" in arguments:
    override = Path(__file__).with_name("windows-hdf5-static.cmake").resolve()
    arguments.append(f"-DCMAKE_PROJECT_HDF5_INCLUDE={override}")
os.execv(cmake, [cmake, *arguments])
