cmake_minimum_required(VERSION 3.20)
project(r9stems CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# Point CMAKE_PREFIX_PATH at an extracted libtorch (or a torch wheel's
# share/cmake). Example:
#   cmake -B build -DCMAKE_PREFIX_PATH=/path/to/libtorch -DCMAKE_BUILD_TYPE=Release
find_package(Torch REQUIRED)

add_library(r9stems SHARED r9stems.cpp)
target_link_libraries(r9stems PRIVATE "${TORCH_LIBRARIES}")
set_target_properties(r9stems PROPERTIES CXX_VISIBILITY_PRESET hidden)

if(APPLE)
  # libtorch dylibs ship next to libr9stems.dylib in the runtime folder.
  set_target_properties(r9stems PROPERTIES
    INSTALL_RPATH "@loader_path"
    BUILD_WITH_INSTALL_RPATH ON)
elseif(UNIX)
  set_target_properties(r9stems PROPERTIES
    INSTALL_RPATH "$ORIGIN"
    BUILD_WITH_INSTALL_RPATH ON)
endif()

if(MSVC)
  target_compile_options(r9stems PRIVATE /utf-8)
endif()
