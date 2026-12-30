include(ECMAddTests)

find_package(Qt6 ${QT_MIN_VERSION} REQUIRED COMPONENTS Test)

function(kommissar_test name)
    ecm_add_test(${name}.cpp TEST_NAME ${name} LINK_LIBRARIES kommissargui Qt6::Test ${ARGN})
    target_compile_definitions(${name} PRIVATE
        ENGINE_PROGRAM="${CMAKE_BINARY_DIR}/bin/kommissar"
        PROTOCOL_EXAMPLES="${CMAKE_SOURCE_DIR}/protocol/examples"
    )
    add_dependencies(${name} kommissar)
    set_tests_properties(${name} PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen" TIMEOUT 60)
endfunction()

kommissar_test(framingtest)
kommissar_test(workerclienttest)
kommissar_test(documenttest)
kommissar_test(windowtest kommissarguiplugin Qt6::QuickControls2)
