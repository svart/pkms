use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque, hash_map::Entry},
    path::Path,
};

#[derive(Default)]
pub struct Neighbors<'a> {
    pub incoming: BTreeSet<&'a Path>,
    pub outgoing: BTreeSet<&'a Path>,
}

pub fn connectivity<'a>(
    edges: impl IntoIterator<Item = (&'a Path, &'a Path)>,
) -> BTreeMap<&'a Path, Neighbors<'a>> {
    let mut result = BTreeMap::<_, Neighbors<'_>>::new();
    for (source, target) in edges {
        if source != target {
            result.entry(source).or_default().outgoing.insert(target);
            result.entry(target).or_default().incoming.insert(source);
        }
    }
    result
}

pub fn shortest_path<'a, T: 'a>(
    edges: impl IntoIterator<Item = (&'a T, &'a T)>,
    from: &'a T,
    to: &Path,
    path_of: impl Fn(&T) -> &Path,
) -> Vec<&'a T> {
    let mut adjacency: HashMap<&Path, Vec<&T>> = HashMap::new();
    for (source, target) in edges {
        adjacency.entry(path_of(source)).or_default().push(target);
        adjacency.entry(path_of(target)).or_default().push(source);
    }

    let mut queue = VecDeque::from([from]);
    let mut parent = HashMap::from([(path_of(from), None)]);
    while let Some(location) = queue.pop_front() {
        if path_of(location) == to {
            let mut route = vec![location];
            let mut path = path_of(location);
            while let Some(previous) = parent[path] {
                route.push(previous);
                path = path_of(previous);
            }
            route.reverse();
            return route;
        }
        if let Some(neighbors) = adjacency.get(path_of(location)) {
            for neighbor in neighbors {
                if let Entry::Vacant(entry) = parent.entry(path_of(neighbor)) {
                    entry.insert(Some(location));
                    queue.push_back(neighbor);
                }
            }
        }
    }
    Vec::new()
}
