cmake_minimum_required(VERSION 3.21)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
# macOS builds are x86_64; iOS must stay arm64 (set by the Geode SDK)
if (NOT GEODE_TARGET_PLATFORM STREQUAL "iOS")
    set(CMAKE_OSX_ARCHITECTURES "x86_64")
endif()
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON) # generate compile_commands.json for clangd

# Windows is the default target, Android builds pass their own platform
if (NOT DEFINED GEODE_TARGET_PLATFORM AND NOT DEFINED ANDROID_ABI)
    set(GEODE_TARGET_PLATFORM "Win64")
endif()

project(zcblive VERSION 1.0.0)

# Set up the mod binary
add_library(${PROJECT_NAME} SHARED src/main.cpp)

# Statically link the Rust library
add_library(zcblive_rust STATIC IMPORTED)

if (ANDROID)
    # The Rust library is built beforehand with cargo-ndk (see
    # .github/workflows/multi-platform.yml):
    #   cd live && cargo ndk -t arm64-v8a build --release --features geode
    if (ANDROID_ABI STREQUAL "arm64-v8a")
        set(ZCB_RUST_TRIPLE "aarch64-linux-android")
    elseif (ANDROID_ABI STREQUAL "armeabi-v7a")
        set(ZCB_RUST_TRIPLE "armv7-linux-androideabi")
    else()
        message(FATAL_ERROR "Unsupported Android ABI: ${ANDROID_ABI}")
    endif()

    set(ZCB_RUST_LIB ${CMAKE_CURRENT_SOURCE_DIR}/live/target/${ZCB_RUST_TRIPLE}/release/libzcblive.a)
    if (NOT EXISTS ${ZCB_RUST_LIB})
        message(FATAL_ERROR
            "Missing ${ZCB_RUST_LIB}. Build the Rust library first:\n"
            "  cd live && cargo ndk -t ${ANDROID_ABI} build --release --features geode")
    endif()
    set_target_properties(zcblive_rust PROPERTIES IMPORTED_LOCATION ${ZCB_RUST_LIB})
    target_link_libraries(${PROJECT_NAME} zcblive_rust log android GLESv2)
    # don't export the Rust runtime symbols (could clash with the game / other mods)
    target_link_options(${PROJECT_NAME} PRIVATE -Wl,--exclude-libs,ALL)
elseif (GEODE_TARGET_PLATFORM STREQUAL "iOS")
    # The Rust part is built beforehand (see .github/workflows/multi-platform.yml):
    #   cd live && cargo build --release --features geode --target aarch64-apple-ios
    set(ZCB_RUST_LIB ${CMAKE_CURRENT_SOURCE_DIR}/live/target/aarch64-apple-ios/release/libzcblive.a)
    if (NOT EXISTS ${ZCB_RUST_LIB})
        message(FATAL_ERROR "Missing ${ZCB_RUST_LIB}. Build the Rust library first.")
    endif()
    set_target_properties(zcblive_rust PROPERTIES IMPORTED_LOCATION ${ZCB_RUST_LIB})
    target_link_libraries(${PROJECT_NAME} zcblive_rust
        "-framework CoreFoundation" "-framework CoreAudio" "-framework AudioToolbox"
        "-framework Security" "-framework OpenGLES" resolv c++)
else()
    add_subdirectory(${CMAKE_SOURCE_DIR}/live)

    # this is so bad
    set_target_properties(zcblive_rust PROPERTIES IMPORTED_LOCATION ${CMAKE_CURRENT_SOURCE_DIR}/live/target/release/zcblive.lib)
    target_link_libraries(${PROJECT_NAME} zcblive_rust)
endif()

if (NOT DEFINED ENV{GEODE_SDK})
    message(FATAL_ERROR "Unable to find Geode SDK! Please define GEODE_SDK environment variable to point to Geode")
else()
    message(STATUS "Found Geode: $ENV{GEODE_SDK}")
endif()

add_subdirectory($ENV{GEODE_SDK} ${CMAKE_CURRENT_BINARY_DIR}/geode)

# Set up dependencies, resources, link Geode
setup_geode_mod(${PROJECT_NAME})
