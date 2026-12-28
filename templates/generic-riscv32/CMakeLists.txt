cmake_minimum_required(VERSION 3.20)
project({{project_name}} C ASM)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
set(CMAKE_ASM_COMPILER ${CMAKE_C_COMPILER})

set(MCU_FLAGS -march={{arch}} -mabi={{abi}} -ffunction-sections -fdata-sections)
add_executable({{project_name}} src/main.c startup/startup.s)
target_compile_options({{project_name}} PRIVATE ${MCU_FLAGS} -g -O0 -Wall)
target_link_options({{project_name}} PRIVATE ${MCU_FLAGS}
    -T ${CMAKE_CURRENT_SOURCE_DIR}/linker.ld
    -nostdlib -Wl,--gc-sections
    -Wl,-Map=${CMAKE_CURRENT_BINARY_DIR}/{{project_name}}.map)
set_target_properties({{project_name}} PROPERTIES
    LINK_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/linker.ld"
    SUFFIX ".elf")
