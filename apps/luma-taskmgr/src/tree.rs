use crate::model::{Key, Task};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Tree {
    pub active: bool,
    pub closed: HashSet<Key>,
    pub parent: Vec<Option<usize>>,
    pub children: Vec<Vec<usize>>,
    pub depth: Vec<usize>,
    pub matched: Vec<bool>,
    pub count: usize,
}

impl Tree {
    // 仅关联可核实早于子进程启动的父进程。
    pub fn arrange(&mut self, tasks: &[Task], order: &mut Vec<usize>, q: &str) {
        let ids: HashMap<_, _> = tasks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.key.pid, i))
            .collect();
        self.closed
            .retain(|k| ids.get(&k.pid).is_some_and(|&i| tasks[i].key == *k));
        self.parent = tasks
            .iter()
            .map(|t| {
                let &index = ids.get(&t.parent)?;
                let born = tasks[index].key.born;
                (t.parent != 0 && born > 0 && born < t.key.born).then_some(index)
            })
            .collect();
        self.depth = vec![0; tasks.len()];
        self.children = vec![vec![]; tasks.len()];
        self.matched = tasks.iter().map(|t| t.matches(q)).collect();
        self.count = self.matched.iter().filter(|&&x| x).count();
        let mut roots = Vec::new();
        for &index in order.iter() {
            if let Some(p) = self.parent[index] {
                self.children[p].push(index)
            } else {
                roots.push(index)
            }
        }
        if !self.active {
            order.retain(|&i| self.matched[i]);
            return;
        }
        let mut include = self.matched.clone();
        if !q.is_empty() {
            for i in 0..tasks.len() {
                if !self.matched[i] {
                    continue;
                }
                let mut next = self.parent[i];
                while let Some(p) = next {
                    if include[p] {
                        break;
                    }
                    include[p] = true;
                    next = self.parent[p];
                }
            }
        }
        order.clear();
        let mut stack: Vec<_> = roots.into_iter().rev().collect();
        while let Some(i) = stack.pop() {
            if !include[i] {
                continue;
            }
            order.push(i);
            if q.is_empty() && self.closed.contains(&tasks[i].key) {
                continue;
            }
            for &j in self.children[i].iter().rev() {
                self.depth[j] = self.depth[i] + 1;
                stack.push(j);
            }
        }
    }
    pub fn reveal(&mut self, index: usize, tasks: &[Task]) {
        let mut next = self.parent[index];
        while let Some(p) = next {
            self.closed.remove(&tasks[p].key);
            next = self.parent[p];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(pid: u32, born: u64, parent: u32) -> Task {
        Task {
            key: Key { pid, born },
            parent,
            name: format!("proc{pid}"),
            ..Default::default()
        }
    }
    #[test]
    fn sorted_siblings_filter_and_reveal() {
        let tasks = [
            sample(1, 1, 0),
            sample(2, 2, 1),
            sample(3, 3, 1),
            sample(4, 4, 2),
        ];
        let mut tree = Tree {
            active: true,
            ..Default::default()
        };
        let mut order = vec![3, 2, 1, 0];
        tree.arrange(&tasks, &mut order, "");
        assert_eq!(order, [0, 2, 1, 3]);
        assert_eq!(tree.depth, [0, 1, 1, 2]);
        tree.closed.insert(tasks[0].key);
        tree.arrange(&tasks, &mut order, "");
        assert_eq!(order, [0]);
        order = (0..4).collect();
        tree.arrange(&tasks, &mut order, "proc4");
        assert_eq!(order, [0, 1, 3]);
        assert_eq!(tree.count, 1);
        tree.reveal(3, &tasks);
        assert!(tree.closed.is_empty());
    }
    #[test]
    fn never_links_reused_unknown_or_cyclic_parents() {
        let tasks = [
            sample(5, 10, 1),
            sample(6, 2, 5),
            sample(8, 0, 6),
            sample(9, 11, 9),
            sample(10, 13, 8),
        ];
        let mut tree = Tree {
            active: true,
            ..Default::default()
        };
        tree.closed.insert(Key { pid: 5, born: 1 });
        let mut order = (0..5).collect();
        tree.arrange(&tasks, &mut order, "");
        assert_eq!(order, [0, 1, 2, 3, 4]);
        assert!(tree.closed.is_empty());
        assert!(tree.parent.iter().all(Option::is_none));
    }
}
