//! Performance benchmarks for the cache abstraction layer
//!
//! Measures trait overhead, throughput, and concurrent access patterns.

#![expect(
    clippy::unwrap_used,
    clippy::significant_drop_tightening,
    missing_docs,
    reason = "benchmark setup; criterion macros generate undocumented items"
)]

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use hdbconnect_mcp::cache::{
    CacheBackend, CacheConfig, CacheEntry, CacheKey, CacheProvider, CacheScope, InMemoryCache,
    NoopCache, TracedCache, create_cache,
};
use tokio::runtime::Runtime;

fn table_key(schema: &str, table: &str) -> CacheKey {
    let entry = CacheEntry::TableSchema {
        schema: Some(schema.to_owned()),
        table: table.to_owned(),
    };
    CacheKey::new(CacheScope::Shared, entry)
}

fn create_test_key(index: usize) -> CacheKey {
    table_key("bench_schema", &format!("table_{index}"))
}

fn create_test_value(size: usize) -> Vec<u8> {
    vec![0u8; size]
}

fn bench_trait_overhead(c: &mut Criterion) {
    let rt = Runtime::new().unwrap();
    let mut group = c.benchmark_group("trait_overhead");

    let direct_cache = InMemoryCache::new();
    let key = create_test_key(0);
    let value = create_test_value(100);

    rt.block_on(async {
        direct_cache.set(&key, &value, None).await.unwrap();
    });

    // Direct InMemoryCache call
    group.bench_function("direct_inmemory_get", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(direct_cache.get(&key).await);
        });
    });

    // Arc<dyn CacheProvider> dispatch
    let dyn_cache: Arc<dyn CacheProvider> = Arc::new(InMemoryCache::new());
    rt.block_on(async {
        dyn_cache.set(&key, &value, None).await.unwrap();
    });

    group.bench_function("arc_dyn_provider_get", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(dyn_cache.get(&key).await);
        });
    });

    // NoopCache baseline
    let noop_cache = NoopCache::new();
    group.bench_function("noop_get", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(noop_cache.get(&key).await);
        });
    });

    // TracedCache wrapper overhead
    let traced_cache = TracedCache::new(InMemoryCache::new(), "bench");
    rt.block_on(async {
        traced_cache.set(&key, &value, None).await.unwrap();
    });

    group.bench_function("traced_cache_get", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(traced_cache.get(&key).await);
        });
    });

    group.finish();
}

fn bench_inmemory_throughput(c: &mut Criterion) {
    let rt = Runtime::new().unwrap();
    let mut group = c.benchmark_group("inmemory_throughput");

    for size in [64, 256, 1024, 4096] {
        group.throughput(Throughput::Bytes(size as u64));

        let cache = InMemoryCache::new();
        let key = create_test_key(0);
        let value = create_test_value(size);

        group.bench_with_input(BenchmarkId::new("set", size), &size, |b, _| {
            b.to_async(&rt).iter(|| async {
                cache.set(&key, &value, None).await.unwrap();
            });
        });

        rt.block_on(async {
            cache.set(&key, &value, None).await.unwrap();
        });

        group.bench_with_input(BenchmarkId::new("get", size), &size, |b, _| {
            b.to_async(&rt).iter(|| async {
                let _ = black_box(cache.get(&key).await);
            });
        });
    }

    // Get vs miss
    let cache = InMemoryCache::new();
    let hit_key = create_test_key(0);
    let miss_key = create_test_key(9999);
    let value = create_test_value(100);

    rt.block_on(async {
        cache.set(&hit_key, &value, None).await.unwrap();
    });

    group.bench_function("get_hit", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(cache.get(&hit_key).await);
        });
    });

    group.bench_function("get_miss", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(cache.get(&miss_key).await);
        });
    });

    group.finish();
}

fn bench_ttl_overhead(c: &mut Criterion) {
    let rt = Runtime::new().unwrap();
    let mut group = c.benchmark_group("ttl_overhead");

    let cache_no_ttl = InMemoryCache::new();
    let cache_with_ttl = InMemoryCache::new().with_default_ttl(Duration::from_mins(5));

    let key = create_test_key(0);
    let value = create_test_value(100);

    group.bench_function("set_no_ttl", |b| {
        b.to_async(&rt).iter(|| async {
            cache_no_ttl.set(&key, &value, None).await.unwrap();
        });
    });

    group.bench_function("set_with_default_ttl", |b| {
        b.to_async(&rt).iter(|| async {
            cache_with_ttl.set(&key, &value, None).await.unwrap();
        });
    });

    group.bench_function("set_explicit_ttl", |b| {
        let ttl = Some(Duration::from_mins(1));
        b.to_async(&rt).iter(|| async {
            cache_no_ttl.set(&key, &value, ttl).await.unwrap();
        });
    });

    // Get with TTL check overhead
    rt.block_on(async {
        cache_no_ttl.set(&key, &value, None).await.unwrap();
        cache_with_ttl.set(&key, &value, None).await.unwrap();
    });

    group.bench_function("get_no_ttl_check", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(cache_no_ttl.get(&key).await);
        });
    });

    group.bench_function("get_with_ttl_check", |b| {
        b.to_async(&rt).iter(|| async {
            let _ = black_box(cache_with_ttl.get(&key).await);
        });
    });

    group.finish();
}

#[expect(clippy::too_many_lines, reason = "one benchmark group with many cases")]
fn bench_concurrent_access(c: &mut Criterion) {
    let mut group = c.benchmark_group("concurrent_access");
    group.sample_size(50);

    for num_tasks in [1, 2, 4, 8] {
        group.bench_with_input(
            BenchmarkId::new("concurrent_get", num_tasks),
            &num_tasks,
            |b, &num_tasks| {
                let rt = Runtime::new().unwrap();
                let cache = Arc::new(InMemoryCache::new());
                let value = create_test_value(100);

                rt.block_on(async {
                    for i in 0..100 {
                        let key = create_test_key(i);
                        cache.set(&key, &value, None).await.unwrap();
                    }
                });

                b.to_async(&rt).iter(|| {
                    let cache = cache.clone();
                    async move {
                        let handles: Vec<_> = (0..num_tasks)
                            .map(|task_id| {
                                let cache = cache.clone();
                                tokio::spawn(async move {
                                    for i in 0..100 {
                                        let key = create_test_key((task_id * 100 + i) % 100);
                                        let _ = cache.get(&key).await;
                                    }
                                })
                            })
                            .collect();

                        for handle in handles {
                            handle.await.unwrap();
                        }
                    }
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("concurrent_set", num_tasks),
            &num_tasks,
            |b, &num_tasks| {
                let rt = Runtime::new().unwrap();
                let cache = Arc::new(InMemoryCache::new());
                let value = create_test_value(100);

                b.to_async(&rt).iter(|| {
                    let cache = cache.clone();
                    let value = value.clone();
                    async move {
                        let handles: Vec<_> = (0..num_tasks)
                            .map(|task_id| {
                                let cache = cache.clone();
                                let value = value.clone();
                                tokio::spawn(async move {
                                    for i in 0..100 {
                                        let key = create_test_key(task_id * 100 + i);
                                        cache.set(&key, &value, None).await.unwrap();
                                    }
                                })
                            })
                            .collect();

                        for handle in handles {
                            handle.await.unwrap();
                        }
                    }
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("concurrent_mixed", num_tasks),
            &num_tasks,
            |b, &num_tasks| {
                let rt = Runtime::new().unwrap();
                let cache = Arc::new(InMemoryCache::new());
                let value = create_test_value(100);

                rt.block_on(async {
                    for i in 0..50 {
                        let key = create_test_key(i);
                        cache.set(&key, &value, None).await.unwrap();
                    }
                });

                b.to_async(&rt).iter(|| {
                    let cache = cache.clone();
                    let value = value.clone();
                    async move {
                        let handles: Vec<_> = (0..num_tasks)
                            .map(|task_id| {
                                let cache = cache.clone();
                                let value = value.clone();
                                tokio::spawn(async move {
                                    for i in 0..100 {
                                        let key = create_test_key((task_id * 100 + i) % 100);
                                        if i % 3 == 0 {
                                            cache.set(&key, &value, None).await.unwrap();
                                        } else {
                                            let _ = cache.get(&key).await;
                                        }
                                    }
                                })
                            })
                            .collect();

                        for handle in handles {
                            handle.await.unwrap();
                        }
                    }
                });
            },
        );
    }

    group.bench_function("get_1mib_8_readers", |b| {
        let rt = Runtime::new().unwrap();
        let cache = InMemoryCache::new();
        let key = create_test_key(0);
        rt.block_on(cache.set(&key, &create_test_value(1 << 20), None))
            .unwrap();

        // Every reader does `iters` gets, so the reported time is that of one contended get.
        b.to_async(&rt).iter_custom(|iters| {
            let cache = cache.clone();
            let key = key.clone();
            async move {
                let start = Instant::now();
                let readers: Vec<_> = (0..8)
                    .map(|_| {
                        let cache = cache.clone();
                        let key = key.clone();
                        tokio::spawn(async move {
                            for _ in 0..iters {
                                let _ = black_box(cache.get(&key).await);
                            }
                        })
                    })
                    .collect();
                for reader in readers {
                    reader.await.unwrap();
                }
                start.elapsed()
            }
        });
    });

    group.finish();
}

fn bench_memory_overhead(c: &mut Criterion) {
    let rt = Runtime::new().unwrap();
    let mut group = c.benchmark_group("memory_patterns");

    let cache_100b = InMemoryCache::new();
    let key_100b = create_test_key(0);
    let value_100b = create_test_value(100);

    group.bench_function("entry_set_100b", |b| {
        b.to_async(&rt).iter(|| async {
            cache_100b.set(&key_100b, &value_100b, None).await.unwrap();
        });
    });

    let cache_1kb = InMemoryCache::new();
    let key_1kb = create_test_key(1);
    let value_1kb = create_test_value(1024);

    group.bench_function("entry_set_1kb", |b| {
        b.to_async(&rt).iter(|| async {
            cache_1kb.set(&key_1kb, &value_1kb, None).await.unwrap();
        });
    });

    let cache_with_limit = InMemoryCache::new().with_max_entries(100);
    let value = create_test_value(100);

    rt.block_on(async {
        for i in 0..100 {
            let key = create_test_key(i);
            cache_with_limit.set(&key, &value, None).await.unwrap();
        }
    });

    let eviction_counter = std::sync::atomic::AtomicUsize::new(100);

    group.bench_function("set_with_eviction", |b| {
        b.to_async(&rt).iter(|| {
            let cache = cache_with_limit.clone();
            let i = eviction_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let key = create_test_key(i);
            let v = value.clone();
            async move {
                cache.set(&key, &v, None).await.unwrap();
            }
        });
    });

    let full_cache = InMemoryCache::new().with_max_entries(10_000);
    rt.block_on(async {
        for i in 0..10_000 {
            full_cache
                .set(&create_test_key(i), &value, None)
                .await
                .unwrap();
        }
    });
    let next = std::sync::atomic::AtomicUsize::new(10_000);

    group.bench_function("set_at_default_capacity", |b| {
        b.to_async(&rt).iter(|| {
            let key = create_test_key(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let (cache, value) = (&full_cache, &value);
            async move {
                cache.set(&key, value, None).await.unwrap();
            }
        });
    });

    group.finish();
}

fn bench_key_operations(c: &mut Criterion) {
    let mut group = c.benchmark_group("key_operations");

    group.bench_function("key_creation_table_schema", |b| {
        b.iter(|| black_box(table_key("schema", "table")));
    });

    group.bench_function("key_creation_query_result", |b| {
        b.iter(|| {
            let entry = CacheEntry::Query {
                sql: "SELECT * FROM users WHERE id = 1".to_owned(),
                limit: Some(100),
            };
            black_box(CacheKey::new(CacheScope::Shared, entry))
        });
    });

    group.finish();
}

fn bench_create_cache_factory(c: &mut Criterion) {
    let mut group = c.benchmark_group("factory");

    group.bench_function("create_noop", |b| {
        let mut config = CacheConfig::new();
        config.enabled = true;
        config.backend = CacheBackend::Noop;
        b.iter(|| black_box(create_cache(&config)));
    });

    group.bench_function("create_memory", |b| {
        let mut config = CacheConfig::new();
        config.enabled = true;
        config.max_entries = Some(1000);
        b.iter(|| black_box(create_cache(&config)));
    });

    group.bench_function("create_disabled", |b| {
        let config = CacheConfig::new();
        b.iter(|| black_box(create_cache(&config)));
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_trait_overhead,
    bench_inmemory_throughput,
    bench_ttl_overhead,
    bench_concurrent_access,
    bench_memory_overhead,
    bench_key_operations,
    bench_create_cache_factory,
);
criterion_main!(benches);
