#[test]
fn onnx_runtime_initializes_without_external_libraries() {
    let _pcm = voicespace_engine::LivePcm::new();
    let _environment = ort::init().with_name("voicespace-portability-test").build()
        .expect("The bundled ONNX Runtime must initialize on this platform");
}
