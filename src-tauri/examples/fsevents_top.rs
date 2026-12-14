//! Which folders fire FSEvents most over N seconds (default 20), and how many ask for a deep rescan.
fn main() {
    let secs: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let evs = disko_engine::debug_raw_events("/", None, secs, || {});
    let mut by = std::collections::HashMap::<String, (usize, usize)>::new();
    for (p, fl, _) in &evs {
        // Group by the first 6 path components so busy trees show as one line.
        let key: String = p.split('/').take(7).collect::<Vec<_>>().join("/");
        let e = by.entry(key).or_default();
        e.0 += 1;
        if fl & 0x1 != 0 { e.1 += 1; }
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    println!("{} events in {secs} s", evs.len());
    for (k, (n, deep)) in v.into_iter().take(25) {
        println!("{n:>6} {deep:>4} deep  {k}");
    }
}
