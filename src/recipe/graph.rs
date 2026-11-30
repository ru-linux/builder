use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// Dense node indices, deterministic traversal; iterative DFS cannot overflow the call stack.
pub struct Graph {
    pub edges: Vec<Vec<usize>>,
    pub names: Vec<String>,
    pub providers: BTreeMap<String, usize>,
    pub external: BTreeSet<String>,
}
impl Graph {
    pub fn new(recipes: &[Recipe]) -> Result<Self> {
        let mut providers = BTreeMap::new();
        for (i, r) in recipes.iter().enumerate() {
            let mut aliases = list(&r.data, &["package", "provides"])?;
            aliases.push(r.name().into());
            if let Some(t) = get(&r.data, &["subpackages"]).and_then(Value::as_table) {
                aliases.extend(t.keys().cloned());
            }
            if let Some(t) = get(&r.data, &["variants"]).and_then(Value::as_table) {
                for v in t.values() {
                    if optional(v, &["package_suffix"]).is_some() {
                        aliases.push(r.package_name(Some(v)));
                    }
                }
            }
            for alias in aliases {
                if let Some(old) = providers.insert(alias.clone(), i) {
                    if old != i {
                        return Err(error(format!("ambiguous provider: {alias}")));
                    }
                }
            }
        }
        let mut external = BTreeSet::new();
        let mut edges = vec![Vec::new(); recipes.len()];
        for (i, r) in recipes.iter().enumerate() {
            for dep in list(&r.data, &["dependencies", "build"])?
                .into_iter()
                .chain(list(&r.data, &["dependencies", "runtime"])?)
            {
                if let Some(&j) = providers.get(&dep) {
                    edges[i].push(j);
                } else {
                    external.insert(dep);
                }
            }
            edges[i].sort_unstable();
            edges[i].dedup();
        }
        let graph = Self {
            edges,
            names: recipes.iter().map(|r| r.name().into()).collect(),
            providers,
            external,
        };
        graph.order(None)?;
        Ok(graph)
    }
    pub fn order(&self, target: Option<&str>) -> Result<Vec<usize>> {
        let roots: Vec<usize> = match target {
            Some(n) => vec![*self
                .providers
                .get(n)
                .ok_or_else(|| error(format!("unknown package: {n}")))?],
            None => (0..self.names.len()).collect(),
        };
        let mut marks = vec![0_u8; self.names.len()];
        let mut out = Vec::with_capacity(self.names.len());
        for root in roots {
            if marks[root] != 0 {
                continue;
            }
            let mut stack = vec![(root, 0)];
            marks[root] = 1;
            while let Some(&(node, next)) = stack.last() {
                if next == self.edges[node].len() {
                    marks[node] = 2;
                    out.push(node);
                    stack.pop();
                    continue;
                }
                stack.last_mut().expect("nonempty stack").1 += 1;
                let dep = self.edges[node][next];
                match marks[dep] {
                    0 => {
                        marks[dep] = 1;
                        stack.push((dep, 0));
                    }
                    1 => {
                        let start = stack
                            .iter()
                            .position(|(n, _)| *n == dep)
                            .expect("active node");
                        let mut chain: Vec<_> = stack[start..]
                            .iter()
                            .map(|(n, _)| self.names[*n].as_str())
                            .collect();
                        chain.push(&self.names[dep]);
                        return Err(error(format!("dependency cycle: {}", chain.join(" -> "))));
                    }
                    _ => {}
                }
            }
        }
        Ok(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cycle_reports_chain() {
        let g = Graph {
            edges: vec![vec![1], vec![2], vec![0]],
            names: vec!["a".into(), "b".into(), "c".into()],
            providers: BTreeMap::new(),
            external: BTreeSet::new(),
        };
        assert!(g
            .order(None)
            .unwrap_err()
            .to_string()
            .contains("a -> b -> c -> a"));
    }
    #[test]
    fn dependencies_first_and_self_cycles() {
        let mut g = Graph {
            edges: vec![vec![1], vec![]],
            names: vec!["a".into(), "b".into()],
            providers: BTreeMap::new(),
            external: BTreeSet::new(),
        };
        assert_eq!(g.order(None).unwrap(), [1, 0]);
        g.edges[1].push(1);
        assert!(g.order(None).is_err());
    }

    #[test]
    fn provides_and_subpackage_dependencies_resolve_and_collisions_fail() {
        let text = include_str!("../../tests/fixtures/recipes/base/hello/recipe.toml");
        let a = super::super::parser::parse(text, "a".into()).unwrap();
        let mut b = super::super::parser::parse(
            &text.replace("name = \"hello\"", "name = \"other\""),
            "b".into(),
        )
        .unwrap();
        assert!(Graph::new(&[a.clone(), b.clone()]).is_err());
        b.data["package"].as_table_mut().unwrap().remove("provides");
        b.data.as_table_mut().unwrap().remove("subpackages");
        b.data.as_table_mut().unwrap().remove("variants");
        b.data.as_table_mut().unwrap().insert(
            "dependencies".into(),
            "build=['hello-doc','hello-virtual']".parse().unwrap(),
        );
        let g = Graph::new(&[a, b]).unwrap();
        assert_eq!(g.order(Some("other")).unwrap(), [0, 1]);
        assert_eq!(g.edges[1], [0]);
    }
}
