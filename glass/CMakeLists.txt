cmake_minimum_required(VERSION 3.16)
project(hyalo_glass LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
  set(CMAKE_BUILD_TYPE Release)
endif()

if(NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
  message(FATAL_ERROR "hyalo_glass must be built for x64 (Explorer is 64-bit).")
endif()

set(MINHOOK_DIR ${CMAKE_CURRENT_SOURCE_DIR}/third_party/minhook)
add_library(minhook STATIC
  ${MINHOOK_DIR}/src/buffer.c
  ${MINHOOK_DIR}/src/hook.c
  ${MINHOOK_DIR}/src/trampoline.c
  ${MINHOOK_DIR}/src/hde/hde64.c)
target_include_directories(minhook PUBLIC ${MINHOOK_DIR}/include)
set_target_properties(minhook PROPERTIES POSITION_INDEPENDENT_CODE ON)

add_library(hyalo_glass SHARED src/hyalo_glass.cpp)
set_target_properties(hyalo_glass PROPERTIES PREFIX "" OUTPUT_NAME "hyalo_glass")
target_include_directories(hyalo_glass PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../shared)
target_compile_definitions(hyalo_glass PRIVATE UNICODE _UNICODE WIN32_LEAN_AND_MEAN NOMINMAX
  _WIN32_WINNT=0x0A00 WINVER=0x0A00 NTDDI_VERSION=0x0A000006)
target_link_libraries(hyalo_glass PRIVATE minhook user32 gdi32 uxtheme dwmapi advapi32)

if(MSVC)
  # Static CRT: no VC++ redistributable needed inside explorer.exe.
  set_property(TARGET hyalo_glass minhook PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
  target_compile_options(hyalo_glass PRIVATE /W4 /permissive- /EHsc /GS /guard:cf /O2)
  target_link_options(hyalo_glass PRIVATE /GUARD:CF /DYNAMICBASE /NXCOMPAT /OPT:REF /OPT:ICF)
else()
  target_compile_options(hyalo_glass PRIVATE -Wall -Wextra -O2 -fno-exceptions -fno-rtti -fno-strict-aliasing)
  # Fully static runtime: hyalo_glass.dll must not drag libstdc++/libgcc/winpthread DLLs into Explorer.
  target_link_options(hyalo_glass PRIVATE -static -static-libgcc -static-libstdc++ -s
    -Wl,--dynamicbase -Wl,--nxcompat -Wl,--high-entropy-va)
endif()
