# HDF5 1.14's generated H5build_settings.c inserts CMAKE_SHARED_LINKER_FLAGS
# into a C string without escaping cargo-xwin's quoted library paths. This
# hook runs after project()/toolchain initialization. No shared library is
# produced in this build, so those flags are unused and can safely be empty.
if(CMAKE_CROSSCOMPILING AND CMAKE_SYSTEM_NAME STREQUAL "Windows" AND NOT BUILD_SHARED_LIBS)
    set(CMAKE_SHARED_LINKER_FLAGS "" CACHE STRING "Unused for static Windows HDF5" FORCE)
endif()
