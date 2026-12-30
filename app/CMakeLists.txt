# Qt's generated plugin sources refer to directories that may not exist.
add_compile_options(-Wno-missing-include-dirs)

# Everything except main(), so that the tests can use it too.
add_library(kommissargui STATIC
    src/document.cpp
    src/document.h
    src/framing.cpp
    src/framing.h
    src/memoryfile.cpp
    src/memoryfile.h
    src/pageitem.cpp
    src/pageitem.h
    src/settings.cpp
    src/settings.h
    src/texts.cpp
    src/texts.h
    src/workerclient.cpp
    src/workerclient.h
)
target_include_directories(kommissargui PUBLIC src)
target_link_libraries(kommissargui PUBLIC Qt6::Core Qt6::Qml Qt6::Quick KF6::I18n KF6::I18nQml)
target_compile_definitions(kommissargui PRIVATE TRANSLATION_DOMAIN="kommissar")

ecm_add_qml_module(kommissargui URI io.github.stainless5166.kommissar GENERATE_PLUGIN_SOURCE
    QML_FILES qml/DocumentView.qml qml/Main.qml qml/SettingsPage.qml
)
ecm_finalize_qml_module(kommissargui)

add_executable(kommissar-gui src/main.cpp)
target_compile_definitions(kommissar-gui PRIVATE
    TRANSLATION_DOMAIN="kommissar"
    KOMMISSAR_VERSION="${PROJECT_VERSION}"
)
target_link_libraries(kommissar-gui PRIVATE
    kommissargui kommissarguiplugin Qt6::Gui Qt6::QuickControls2 KF6::CoreAddons KF6::I18n
)
add_dependencies(kommissar-gui kommissar)

install(TARGETS kommissar-gui ${KDE_INSTALL_TARGETS_DEFAULT_ARGS})
install(PROGRAMS data/io.github.stainless5166.kommissar.desktop DESTINATION ${KDE_INSTALL_APPDIR})
install(FILES data/io.github.stainless5166.kommissar.metainfo.xml DESTINATION ${KDE_INSTALL_METAINFODIR})

if(BUILD_TESTING)
    add_subdirectory(tests)
endif()
