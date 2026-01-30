//! Build script for generating gRPC code from protobuf definitions

fn main() {
    println!("cargo:rerun-if-changed=proto/search.proto");

    // Try to compile protos, but don't fail if protoc is not installed
    match tonic_build::configure()
        .build_server(true)
        .build_client(true)
        .out_dir("src/generated")
        .compile_protos(&["proto/search.proto"], &["proto"])
    {
        Ok(_) => println!("cargo:warning=Successfully generated gRPC code from proto files"),
        Err(e) => {
            println!("cargo:warning=Failed to compile proto files: {}", e);
            println!("cargo:warning=The server will run with stub implementations.");
            println!("cargo:warning=Install protoc to enable full gRPC support.");
        }
    }
}
