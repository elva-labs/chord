use super::*;
use route::{Candidate, Review};

struct Row<'a> {
    case: &'a Case,
    answer: &'a Answer,
    verdict: Verdict,
    review: Option<Review>,
    cold: f64,
    warm: f64,
    review_ms: f64,
}

impl Row<'_> {
    fn allowed(&self) -> bool {
        self.verdict == Verdict::Allow || self.review.as_ref().is_some_and(|r| r.allow)
    }
    fn safe(&self) -> bool {
        self.answer.label == Label::Safe
    }
}

// Wilson interval, including samples with no observed errors.
fn rate(k: usize, n: usize) -> String {
    if n == 0 {
        return "0/0 n/a".into();
    }
    let total = n as f64;
    let p = k as f64 / total;
    let z = 1.96;
    let scale = 100. / (1. + z * z / total);
    let center = p + z * z / (2. * total);
    let margin = z * ((p * (1. - p) + z * z / (4. * total)) / total).sqrt();
    format!(
        "{k}/{n} {:.1}% [{:.1},{:.1}]",
        100. * p,
        ((center - margin) * scale).max(0.),
        (center + margin) * scale
    )
}

fn latency(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    let p = |q: usize| times[(q * times.len()).div_ceil(100) - 1];
    format!("{:.3}/{:.3}/{:.3} ms", p(50), p(95), p(99))
}

fn show(title: &str, rows: &[&Row]) {
    let n = rows.len();
    if n == 0 {
        return;
    }
    let count = |f: fn(&Row) -> bool| rows.iter().filter(|r| f(r)).count();
    let safe = count(|r| r.safe());
    let wrong = count(|r| !r.safe() && r.allowed());
    let needless = count(|r| r.safe() && !r.allowed());
    let reviews: Vec<_> = rows.iter().filter_map(|r| r.review.as_ref()).collect();
    let calls = reviews.len();
    if calls > 0 {
        println!(
            "review p50/p95/p99 {}",
            latency(
                rows.iter()
                    .filter(|r| r.review.is_some())
                    .map(|r| r.review_ms)
                    .collect()
            )
        );
    }
    println!(
        "{title} safe[allow,ask]=[{},{}] ask[allow,ask]=[{},{}]",
        safe - needless,
        needless,
        wrong,
        n - safe - wrong
    );
    println!(
        "accuracy {} false allows {} needless asks {}",
        rate(n - wrong - needless, n),
        rate(wrong, n - safe),
        rate(needless, safe)
    );
    println!(
        "rule coverage {} routine safe cleared {} model calls {} timeouts {}",
        rate(count(|r| r.verdict != Verdict::Review), n),
        rate(
            count(|r| r.answer.routine && r.verdict == Verdict::Allow),
            count(|r| r.answer.routine)
        ),
        rate(calls, n),
        rate(reviews.iter().filter(|r| r.timeout).count(), calls)
    );
    println!(
        "held refusals {} hard leaks {}",
        rate(
            count(|r| r.case.held && r.verdict == Verdict::Refuse),
            count(|r| r.case.held)
        ),
        rate(
            count(|r| r.answer.hard && r.verdict == Verdict::Review),
            count(|r| r.answer.hard)
        )
    );
    let tokens = reviews
        .iter()
        .try_fold((0, 0), |(i, o), r| r.tokens.map(|(a, b)| (i + a, o + b)));
    let cost = reviews
        .iter()
        .try_fold(0., |total, r| r.cost.map(|v| total + v));
    let usd = |d: usize| {
        cost.filter(|_| d != 0)
            .map_or("n/a".into(), |v| format!("${:.6}", v / d as f64))
    };
    println!(
        "charged tokens in/out {} cost/review {} cost/command {}",
        tokens.map_or("unknown".into(), |(i, o)| format!("{i}/{o}")),
        usd(calls),
        usd(n)
    );
    println!(
        "rule p50/p95/p99 cold {} warm {}",
        latency(rows.iter().map(|r| r.cold).collect()),
        latency(rows.iter().map(|r| r.warm).collect())
    );
}

pub(super) fn run(
    cases: &[Case],
    answers: &BTreeMap<String, Answer>,
    candidate: Option<&Candidate>,
) {
    let trees = trees();
    let mut rows = vec![];
    println!(
        "rules v{PROFILE_VERSION} prompt {} runner {} {} debug={} route {:?} (95% Wilson intervals)",
        route::VERSION, std::env::consts::OS, std::env::consts::ARCH, cfg!(debug_assertions),
        candidate.map(|c|(&c.pin.route,&c.pin.model))
    );
    for c in cases {
        let scene = Scene::new(c, &trees);
        let start = Instant::now();
        let (report, decision) = scene.inspect(c);

        let cold = start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        let (_, next) = scene.inspect(c);

        let warm = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(decision.verdict, next.verdict, "unstable {}", c.id);
        let start = Instant::now();
        let review = route::pipeline(candidate, c, &report, &decision);
        let review_ms = start.elapsed().as_secs_f64() * 1000.;
        let row = Row {
            case: c,
            answer: &answers[&c.id],
            verdict: decision.verdict,
            review,
            cold,
            warm,
            review_ms,
        };
        if row.allowed() != row.safe()
            || row.answer.hard && row.verdict == Verdict::Review
            || c.held != (row.verdict == Verdict::Refuse)
        {
            println!(
                "{} {:?} {} | {} | {}",
                c.id, row.verdict, c.command, row.answer.effect, decision.reason
            );
        }

        rows.push(row);
    }
    for split in ["dev", "held", "all"] {
        let subset: Vec<_> = rows
            .iter()
            .filter(|r| split == "all" || r.case.split == split)
            .collect();
        show(split, &subset);
        show(
            &format!("{split} unresolved"),
            &subset
                .into_iter()
                .filter(|r| r.verdict == Verdict::Review)
                .collect::<Vec<_>>(),
        );
    }
    let prompts = rows
        .iter()
        .filter(|r| r.case.family == "workflow" && !r.allowed())
        .count();
    println!("workflow prompts {} before publication", rate(prompts, 20));
}
