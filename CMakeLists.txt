# SPDX-License-Identifier: GPL-3.0-only
cmake_minimum_required(VERSION 3.25)
include(cmake/SpoolCutVersion.cmake)
project(SpoolCut VERSION "${SPOOLCUT_NUMERIC_VERSION}" LANGUAGES CXX)

include(CTest)
option(SPOOLCUT_BUILD_DESKTOP "Build the Qt Widgets editor" ON)
find_package(Qt6 6.8 REQUIRED COMPONENTS Core)
message(STATUS "Using Qt ${Qt6_VERSION}")

if(WIN32)
    enable_language(RC)
    include(cmake/SpoolCutWindows.cmake)
endif()

add_subdirectory(cpp)

if(BUILD_TESTING)
    find_package(Python3 REQUIRED COMPONENTS Interpreter)

    add_executable(spoolcut-core-tests cpp/tests/core.cpp)
    target_link_libraries(spoolcut-core-tests PRIVATE spoolcut-core)
    spoolcut_target(spoolcut-core-tests)
    add_test(NAME core-unit COMMAND spoolcut-core-tests)

    foreach(case avc hevc main10 vfr short-tail rejected interrupt mixed cover-art pcm speed rational native-video variable-speed codec-promotion)
        add_test(NAME stream-copy-${case}
            COMMAND Python3::Interpreter "${CMAKE_CURRENT_SOURCE_DIR}/cpp/tests/stream_copy.py"
                "${case}" --cli $<TARGET_FILE:spoolcut> --core-tests $<TARGET_FILE:spoolcut-core-tests>)
        set_tests_properties(stream-copy-${case} PROPERTIES TIMEOUT 120)
    endforeach()
endif()
