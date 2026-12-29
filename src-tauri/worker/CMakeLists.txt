# The dictation engine of macOS, built by scripts/build-whisper.sh.
cmake_minimum_required(VERSION 3.20)
project(agion-whisper LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_subdirectory(${WHISPER_REPO} whisper)
add_executable(whisper-worker whisper_worker.cpp)
# For json.hpp.
target_include_directories(whisper-worker SYSTEM PRIVATE ${WHISPER_REPO}/examples)
target_link_libraries(whisper-worker PRIVATE whisper)
