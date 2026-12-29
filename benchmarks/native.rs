fn workload(iterations: u64, seed: u64) -> u64 {
    let mut state = seed;
    for _ in 0..iterations {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        state ^= state.rotate_right(17);
    }
    return state;
}

fn main() {
    let iterations = std::env::args().nth(1).unwrap().parse::<u64>().unwrap();
    println!("{}", workload(iterations, 123456789));
}
