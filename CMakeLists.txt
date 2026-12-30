cmake_minimum_required(VERSION 3.29)

project(kommissar VERSION 0.1.0 LANGUAGES CXX)

set(QT_MIN_VERSION 6.8.0)
set(KF_MIN_VERSION 6.20.0)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_CXX_SCAN_FOR_MODULES OFF)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
# Lets the analysers have generated code without building everything first.
set(CMAKE_AUTOGEN_ORIGIN_DEPENDS OFF)
if(NOT CMAKE_BUILD_TYPE)
    set(CMAKE_BUILD_TYPE RelWithDebInfo)
endif()

find_package(ECM ${KF_MIN_VERSION} REQUIRED NO_MODULE)
list(APPEND CMAKE_MODULE_PATH ${ECM_MODULE_PATH})

include(KDEInstallDirs)
include(KDECMakeSettings)
include(KDECompilerSettings NO_POLICY_SCOPE)
include(ECMFindQmlModule)
include(ECMQmlModule)
include(FeatureSummary)

find_package(Qt6 ${QT_MIN_VERSION} REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2)
find_package(KF6 ${KF_MIN_VERSION} REQUIRED COMPONENTS CoreAddons I18n)
ecm_find_qmlmodule(org.kde.kirigami REQUIRED)
find_package(Corrosion 0.5 REQUIRED)

# Both programs go to build/bin, side by side as they are when installed. The
# application only ever looks for the engine next to itself.
corrosion_import_crate(MANIFEST_PATH Cargo.toml CRATES kommissar-cli LOCKED)
corrosion_set_env_vars(kommissar "CARGO_TERM_COLOR=never")
set_target_properties(kommissar PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/bin")
install(PROGRAMS "$<TARGET_FILE:kommissar>" DESTINATION ${KDE_INSTALL_BINDIR})

# Resolve every symbol at startup, so that the lookup tables become read-only.
add_link_options(LINKER:-z,relro,-z,now)

add_subdirectory(app)

feature_summary(WHAT ALL FATAL_ON_MISSING_REQUIRED_PACKAGES)
