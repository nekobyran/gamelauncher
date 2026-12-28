//! Published Windows x64 payload allowlists from Flutter RuntimeComponentCatalog.
use super::Suite;

pub(super) const RIFE: Suite = Suite {
    executable: "rife-ncnn-vulkan-20221029-windows/rife-ncnn-vulkan.exe",
    working_directory: "rife-ncnn-vulkan-20221029-windows",
    files: &[
        (
            "rife-ncnn-vulkan-20221029-windows/rife-ncnn-vulkan.exe",
            "4b970319db2814c82b15fceed8193151560a676a9eb63f20d4877be77b98f44f",
        ),
        (
            "rife-ncnn-vulkan-20221029-windows/vcomp140.dll",
            "54fe6b087528b33c2969143d811eb62f1bd49071d37de9db0745fc079764d698",
        ),
        (
            "rife-ncnn-vulkan-20221029-windows/rife-v4.6/flownet.bin",
            "f334ed2260149ce0188a6dcf049844e8b0cdd912e01cbcfb63553157d2508958",
        ),
        (
            "rife-ncnn-vulkan-20221029-windows/rife-v4.6/flownet.param",
            "28df14d57a225725ee5386f52eba422488450d37c9f40800ed4f62e8ba846692",
        ),
    ],
};

pub(super) const REAL_ESRGAN: Suite = Suite {
    executable: "realesrgan-ncnn-vulkan.exe",
    working_directory: ".",
    files: &[
        (
            "realesrgan-ncnn-vulkan.exe",
            "07e49f7cbb4ede01ae4dd4c399d3a7e5846e3d2085c3128eff881e55cb7b1a0c",
        ),
        (
            "vcomp140.dll",
            "8f72ef2e483465444b2059fc6744d6cb22cd8d8a27f6fa56befd2a42dcd0f78b",
        ),
        (
            "vcomp140d.dll",
            "34980f5a28002967d4f2659b10a417b1b9a242e240195947c89195083d146c53",
        ),
        (
            "models/realesr-animevideov3-x2.bin",
            "548a36f9c3f4ab8da56cd3b13badf23968bee207b396dad14d04b830e5f2ab2d",
        ),
        (
            "models/realesr-animevideov3-x2.param",
            "b88ff4f00ebf019a7fdac17fdd45a7fd3665d37509efc5baf2e4da2e24420a04",
        ),
    ],
};
