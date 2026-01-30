//! Benchmarks for indexing performance

use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};

fn bench_ngram_generation(c: &mut Criterion) {
    use sparse_ngram::{NgramBuilder, SparseNgramBuilder};

    let text = "fn main() { println!(\"Hello, world!\"); }".repeat(100);

    let mut group = c.benchmark_group("ngram_generation");
    group.throughput(Throughput::Bytes(text.len() as u64));

    group.bench_function("build_ngrams", |b| {
        let builder = NgramBuilder::default();
        b.iter(|| {
            let mut count = 0;
            builder.build_ngrams(black_box(&text), |_| count += 1);
            count
        })
    });

    group.bench_function("build_covering_ngrams", |b| {
        let builder = NgramBuilder::default();
        let options = sparse_ngram::NgramBuilderOptions::default();
        b.iter(|| {
            let mut count = 0;
            builder.build_covering_ngrams(black_box(&text), |_| count += 1, options);
            count
        })
    });

    group.finish();
}

criterion_group!(benches, bench_ngram_generation);
criterion_main!(benches);
