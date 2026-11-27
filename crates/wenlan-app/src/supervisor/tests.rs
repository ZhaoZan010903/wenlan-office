use super::*;

#[test]
fn interrupted_utf8_pipe_retains_the_last_complete_session() {
    let seed = recovery_fixture();
    let mut stream = serde_json::to_vec(&Notice::State(seed.clone())).unwrap();
    stream.extend_from_slice(b"\n{\"State\":{\"text\":\"\xe6\x96");
    let mut states = Vec::new();
    read_notices(stream.as_slice(), |event| {
        if let Notice::State(s) = event {
            states.push(s);
        }
    })
    .unwrap();
    assert_eq!(states, [seed]);
}
