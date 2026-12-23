// Several shaders include this file by more than one way. Declared twice, the mode
// is an error since SPIRV-Tools 2026 (see AUTOSUBS-PATCH.md).
#ifndef RTE_GLSL
#define RTE_GLSL

#if RTE16
#extension GL_EXT_spirv_intrinsics : enable
spirv_execution_mode(capabilities = [4467], 4462, 16); // RoundingModeRTE, 16 bits
#endif // RTE16

#endif // RTE_GLSL
