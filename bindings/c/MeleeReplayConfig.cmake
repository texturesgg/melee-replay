# Drop-in CMake package config for prebuilt melee-replay C release archives.
#
# Usage:
#   list(APPEND CMAKE_PREFIX_PATH "/path/to/melee-replay-c-<target>")
#   find_package(MeleeReplay REQUIRED)
#   target_link_libraries(my_app PRIVATE MeleeReplay::static)  # or MeleeReplay::shared

get_filename_component(_mr_root "${CMAKE_CURRENT_LIST_DIR}/../../.." ABSOLUTE)

if(NOT TARGET MeleeReplay::static)
    if(WIN32 AND MSVC)
        set(_mr_static_lib "${_mr_root}/lib/melee_replay.lib")
    else()
        set(_mr_static_lib "${_mr_root}/lib/libmelee_replay.a")
    endif()
    if(EXISTS "${_mr_static_lib}")
        add_library(MeleeReplay::static STATIC IMPORTED)
        set_target_properties(MeleeReplay::static PROPERTIES
            IMPORTED_LOCATION "${_mr_static_lib}"
            INTERFACE_INCLUDE_DIRECTORIES "${_mr_root}/include"
            INTERFACE_COMPILE_DEFINITIONS "MELEE_REPLAY_STATIC"
        )
        if(WIN32)
            set_property(TARGET MeleeReplay::static APPEND PROPERTY INTERFACE_LINK_LIBRARIES ws2_32 userenv bcrypt ntdll)
        else()
            set_property(TARGET MeleeReplay::static APPEND PROPERTY INTERFACE_LINK_LIBRARIES pthread dl m)
        endif()
    endif()
endif()

if(NOT TARGET MeleeReplay::shared)
    if(WIN32 AND MSVC)
        set(_mr_shared_lib "${_mr_root}/lib/melee_replay.dll")
        set(_mr_import_lib "${_mr_root}/lib/melee_replay.dll.lib")
    elseif(APPLE)
        set(_mr_shared_lib "${_mr_root}/lib/libmelee_replay.dylib")
    else()
        set(_mr_shared_lib "${_mr_root}/lib/libmelee_replay.so")
    endif()
    if(EXISTS "${_mr_shared_lib}")
        add_library(MeleeReplay::shared SHARED IMPORTED)
        set_target_properties(MeleeReplay::shared PROPERTIES
            IMPORTED_LOCATION "${_mr_shared_lib}"
            INTERFACE_INCLUDE_DIRECTORIES "${_mr_root}/include"
        )
        if(DEFINED _mr_import_lib AND EXISTS "${_mr_import_lib}")
            set_target_properties(MeleeReplay::shared PROPERTIES IMPORTED_IMPLIB "${_mr_import_lib}")
        endif()
    endif()
endif()

if(NOT TARGET MeleeReplay::MeleeReplay)
    if(TARGET MeleeReplay::static)
        add_library(MeleeReplay::MeleeReplay ALIAS MeleeReplay::static)
    elseif(TARGET MeleeReplay::shared)
        add_library(MeleeReplay::MeleeReplay ALIAS MeleeReplay::shared)
    endif()
endif()

unset(_mr_root)
unset(_mr_static_lib)
unset(_mr_shared_lib)
unset(_mr_import_lib)
