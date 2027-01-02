pub(crate) fn map<Input: Sync, Output: Send>(
    inputs: &[Input],
    transform: impl Fn(&Input) -> Output + Sync,
) -> Vec<Output> {
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    if inputs.len() < 2 || workers == 1 {
        return inputs.iter().map(transform).collect();
    }
    std::thread::scope(|scope| {
        let transform = &transform;
        let jobs = inputs
            .chunks(inputs.len().div_ceil(workers))
            .map(|chunk| scope.spawn(move || chunk.iter().map(transform).collect::<Vec<_>>()))
            .collect::<Vec<_>>();
        jobs.into_iter().flat_map(|job| job.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn parallel_results_keep_input_order() {
        for count in [0, 1, 37] {
            let inputs = (0..count).collect::<Vec<_>>();
            assert_eq!(super::map(&inputs, |n| n * 2), (0..count).map(|n| n * 2).collect::<Vec<_>>());
        }
    }
}
