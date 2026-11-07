//! Node graphs (graph.ts): an optional add-on around a clip or a comp's final chain. Linked nodes read the
//! owner's sources, base mix and chain; extra nodes add sources, mixes, stacks, blends, keys and delays.

use crate::{Memo, composite_over, empty};
use engine::basemix::{base_mix, base_params};
use engine::frame::u8c;
use engine::params::{Params, resolve};
use engine::gpu::Gpu;
use engine::pipeline::{fit_sources, run_chain_with};
use engine::rng::base_mix_rng;
use engine::util::js_round;
use engine::{Frame, Source};
use model::{EffectInstance, Obj};
use modulate::{Graph, NodeSource};
use std::collections::BTreeMap;
use std::rc::Rc;

/// What linked nodes read at a frame: the owner's raw sources, base mix and chain.
pub struct Linked {
    pub sources: Vec<Frame>,
    pub base: Obj,
    pub chain: Vec<EffectInstance>,
}

/// What a graph render needs from its host.
pub trait GraphEnv {
    fn size(&self) -> (usize, usize);
    fn seed(&self) -> f64;
    /// The frame index seed modes count from, for a comp frame.
    fn local(&self, f: f64) -> f64;
    /// The graph as automation makes it at comp frame `f`, or None where it doesn't exist.
    fn graph_at(&self, f: f64) -> Option<Rc<Graph>>;
    /// A source's raw frame at comp frame `f`.
    fn source(&self, s: &NodeSource, f: f64) -> Option<Frame>;
    /// What linked nodes read at comp frame `f` (None: not there).
    fn linked(&self, f: f64) -> Option<Linked>;
    fn memo(&self) -> &Memo;
    fn gpu(&self) -> Option<&dyn Gpu>;
    /// Unique per graph, so memo keys don't collide.
    fn scope(&self) -> &str;
}

/// Evaluate a graph's output at comp frame `f`.
pub fn run_graph(env: &dyn GraphEnv, f: f64) -> Option<Frame> {
    let g = env.graph_at(f)?;
    let out = g.nodes.iter().find(|n| n.kind == "output")?;
    eval_node(env, &out.id, f, None).map(|r| (*r).clone())
}

fn eval_node(env: &dyn GraphEnv, id: &str, f: f64, cut: Option<usize>) -> Option<Rc<Frame>> {
    let k = format!("{}:{id}:{}:{}", env.scope(), model::jsnum::to_js_string(f), cut.map(|c| c.to_string()).unwrap_or_default());
    if let Some(r) = env.memo().borrow().get(&k) {
        return r.clone();
    }
    let r = compute(env, id, f, cut).map(Rc::new);
    env.memo().borrow_mut().insert(k, r.clone());
    r
}

fn compute(env: &dyn GraphEnv, id: &str, f: f64, cut: Option<usize>) -> Option<Frame> {
    let g = env.graph_at(f)?;
    let node = g.node(id)?;
    let (w, h) = env.size();
    let k = w.max(h) as f64 / 1024.0;
    let inputs = g.inputs_of(id);
    let ins: Vec<Option<Rc<Frame>>> = inputs.iter().map(|from| from.as_ref().and_then(|from| eval_node(env, from, f, None))).collect();
    let cover = Params(resolve(base_params(), &Obj::new()));
    match node.kind.as_str() {
        "source" => {
            let s = env.source(node.source.as_ref()?, f)?;
            Some(fit_sources(&[s], w, h, &cover).remove(0).frame)
        }
        "mix" => {
            let own = if node.linked { Some(env.linked(f)?) } else { None };
            let base = Params(resolve(base_params(), own.as_ref().map(|o| &o.base).or(node.base.as_ref()).unwrap_or(&Obj::new())));
            let srcs: Vec<Source> = match &own {
                Some(o) => fit_sources(&o.sources, w, h, &base),
                None => ins.iter().flatten().map(|i| Source::new((**i).clone())).collect(),
            };
            Some(if srcs.is_empty() { empty(w, h) } else { base_mix(&srcs, w, h, &mut base_mix_rng(env.seed()), &base, k) })
        }
        "stack" => {
            let own = if node.linked { Some(env.linked(f)?) } else { None };
            let full: &[EffectInstance] = match &own {
                Some(o) => &o.chain,
                None => node.chain.as_deref().unwrap_or(&[]),
            };
            let chain = match cut {
                Some(c) => &full[..c.min(full.len())],
                None => full,
            };
            let img = ins.first().cloned().flatten().map(|f| (*f).clone()).unwrap_or_else(|| empty(w, h));
            // Source ports: what's wired, else (linked) the owner's own sources, fitted.
            let fallback = match &own {
                Some(o) => fit_sources(&o.sources, w, h, &Params(resolve(base_params(), &o.base))),
                None => vec![],
            };
            let n = (ins.len().saturating_sub(1)).max(fallback.len());
            let sources: Vec<Source> = (0..n)
                .map(|i| match ins.get(i + 1).cloned().flatten() {
                    Some(f) => Source::new((*f).clone()),
                    None => fallback.get(i).cloned().unwrap_or_else(|| Source::new(empty(w, h))),
                })
                .collect();
            let history = |i: usize, n: usize| eval_node(env, id, f - n as f64, Some(i)).map(|r| (*r).clone());
            Some(run_chain_with(img, chain, env.seed(), env.local(f), &sources, &mut BTreeMap::new(), Some(&history), None, None, env.gpu()))
        }
        "blend" => {
            let a = ins.first().cloned().flatten();
            let b = ins.get(1).cloned().flatten();
            match (a, b) {
                (Some(a), Some(b)) => Some(composite_over(Some(&a), &b, node.blend.as_deref().unwrap_or("normal"), node.opacity.unwrap_or(1.0), w, h, None)),
                (a, b) => a.or(b).map(|r| (*r).clone()),
            }
        }
        "key" => {
            let a = ins.first().cloned().flatten();
            let m = ins.get(1).cloned().flatten();
            let (Some(a), Some(m)) = (a.clone(), m) else { return a.map(|r| (*r).clone()) };
            let mut o = (*a).clone();
            let mode = node.key.as_deref().unwrap_or("alpha");
            let md = &m.data;
            for i in (0..o.data.len()).step_by(4) {
                let mut v = if mode.ends_with("luma") {
                    (md[i] as f64 * 0.299 + md[i + 1] as f64 * 0.587 + md[i + 2] as f64 * 0.114) * (md[i + 3] as f64 / 255.0)
                } else {
                    md[i + 3] as f64
                };
                if mode.starts_with("inverse") {
                    v = 255.0 - v;
                }
                o.data[i + 3] = u8c((o.data[i + 3] as f64 * v) / 255.0);
            }
            Some(o)
        }
        "delay" => {
            let from = inputs.first().cloned().flatten()?;
            let n = js_round(node.frames.unwrap_or(0.0)).max(0.0);
            Some(eval_node(env, &from, f - n, None).map(|r| (*r).clone()).unwrap_or_else(|| empty(w, h)))
        }
        "output" => ins.first().cloned().flatten().map(|r| (*r).clone()),
        _ => None,
    }
}
