//! Stamps the git revision, the build time and the target into the binary.

fn main() {
    build_stamp::stamp("WEAVE");
}
