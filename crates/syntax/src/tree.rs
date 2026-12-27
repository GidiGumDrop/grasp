//! A syntax tree in one block of memory: small nodes that name their first child and their next
//! sibling. A parser builds it bottom up with a [`Builder`]; an extractor reads it through
//! [`Node`]. `K` is a language's own kinds of node. Comments are kept beside the tree, not in it.

use rustc_hash::FxHashMap;

/// What a child is to its parent, where the kinds alone do not say.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Field {
    None,
    Alias,
    Alternative,
    Arguments,
    Body,
    Bounds,
    Condition,
    Field,
    Function,
    Left,
    List,
    Name,
    Parameters,
    Path,
    Pattern,
    Result,
    Right,
    Trait,
    Type,
    TypeArguments,
    TypeParameters,
    Value,
}

/// No node: node 0 is a placeholder that no list links to.
const NONE: u32 = 0;

#[derive(Clone, Copy)]
struct Raw<K> {
    start: u32,
    end: u32,
    first: u32,
    next: u32,
    kind: K,
    field: Field,
}

/// One file's tree.
pub struct Tree<'s, K> {
    text: &'s str,
    nodes: Vec<Raw<K>>,
    root: u32,
    /// Where each line begins.
    lines: Vec<u32>,
    /// The span of each comment, in order.
    comments: Vec<(u32, u32)>,
}

impl<'s, K: Copy + PartialEq> Tree<'s, K> {
    pub fn root(&self) -> Node<'_, K> {
        Node {
            tree: self,
            id: self.root,
        }
    }

    /// How many lines the file has.
    pub fn line_count(&self) -> u32 {
        let open = !self.text.is_empty() && !self.text.ends_with('\n');
        self.lines.len() as u32 - 1 + u32::from(open)
    }

    /// The comments that lie between two offsets.
    pub fn comments(&self, start: u32, end: u32) -> &[(u32, u32)] {
        let from = self.comments.partition_point(|c| c.0 < start);
        let to = self.comments.partition_point(|c| c.1 <= end);
        self.comments.get(from..to).unwrap_or_default()
    }

    fn at(&self, id: u32) -> &Raw<K> {
        &self.nodes[id as usize]
    }
}

/// The line, from 1, that holds offset `at`, given where each line begins.
pub fn line_of(lines: &[u32], at: u32) -> u32 {
    lines.partition_point(|&s| s <= at) as u32
}

/// The line, from 1, that holds offset `at` of `text`.
pub fn line_at(text: &str, at: u32) -> u32 {
    let before = text.as_bytes().get(..at as usize).unwrap_or_default();
    1 + memchr::memchr_iter(b'\n', before).count() as u32
}

/// One node of a tree.
pub struct Node<'t, K> {
    tree: &'t Tree<'t, K>,
    id: u32,
}

impl<K> Clone for Node<'_, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for Node<'_, K> {}

impl<K> PartialEq for Node<'_, K> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<'t, K: Copy + PartialEq> Node<'t, K> {
    pub fn kind(self) -> K {
        self.tree.at(self.id).kind
    }

    pub fn start(self) -> u32 {
        self.tree.at(self.id).start
    }

    pub fn end(self) -> u32 {
        self.tree.at(self.id).end
    }

    pub fn text(self) -> &'t str {
        let r = self.tree.at(self.id);
        self.tree
            .text
            .get(r.start as usize..r.end as usize)
            .unwrap_or("")
    }

    /// The line it starts on, from 1.
    pub fn line(self) -> u32 {
        line_of(&self.tree.lines, self.start())
    }

    /// The line it ends on, from 1.
    pub fn end_line(self) -> u32 {
        line_of(&self.tree.lines, self.end().saturating_sub(1))
    }

    /// The comments inside it.
    pub fn comments(self) -> &'t [(u32, u32)] {
        self.tree.comments(self.start(), self.end())
    }

    /// Whether there is a comment in it, or after it where it ends.
    pub fn is_explained(self) -> bool {
        let next = self.tree.comments.iter().find(|c| c.0 >= self.start());
        next.is_some_and(|&(start, _)| {
            let between = self.tree.text.get(self.end() as usize..start as usize);
            between.is_none_or(|t| !t.contains('\n'))
        })
    }

    pub fn children(self) -> Children<'t, K> {
        Children {
            tree: self.tree,
            next: self.tree.at(self.id).first,
        }
    }

    /// The node and all that is in it, each before what it holds.
    pub fn all(self) -> impl Iterator<Item = Self> {
        let (mut next, mut open) = (Some(self), vec![]);
        std::iter::from_fn(move || {
            let n = next?;
            open.push(n.children());
            next = loop {
                match open.last_mut().map(Iterator::next) {
                    Some(None) => open.pop(),
                    found => break found.flatten(),
                };
            };
            Some(n)
        })
    }

    pub fn first(self) -> Option<Self> {
        self.children().next()
    }

    pub fn last(self) -> Option<Self> {
        self.children().last()
    }

    /// The first child that is its `field`.
    pub fn get(self, field: Field) -> Option<Self> {
        self.children().find(|c| c.is(field))
    }

    /// Whether it is that to its parent.
    pub fn is(self, field: Field) -> bool {
        self.tree.at(self.id).field == field
    }
}

/// The children of a node, in order.
pub struct Children<'t, K> {
    tree: &'t Tree<'t, K>,
    next: u32,
}

impl<K> Clone for Children<'_, K> {
    fn clone(&self) -> Self {
        Children {
            tree: self.tree,
            next: self.next,
        }
    }
}

impl<'t, K: Copy + PartialEq> Iterator for Children<'t, K> {
    type Item = Node<'t, K>;

    fn next(&mut self) -> Option<Node<'t, K>> {
        if self.next == NONE {
            return None;
        }
        let id = self.next;
        self.next = self.tree.at(id).next;
        Some(Node {
            tree: self.tree,
            id,
        })
    }
}

/// The number of each call in a file, from 1, in the order they are first asked for.
#[derive(Default)]
pub struct Sites(FxHashMap<(u32, u32), u32>);

impl Sites {
    pub fn of<K: Copy + PartialEq>(&mut self, n: Node<'_, K>) -> u32 {
        let next = self.0.len() as u32 + 1;
        *self.0.entry((n.start(), n.end())).or_insert(next)
    }
}

/// Where a builder stood, to go back to when a reading of the source did not work out.
#[derive(Clone, Copy)]
pub struct Saved {
    nodes: usize,
    pending: usize,
}

/// Builds a tree from its leaves up. Finished nodes wait in order until the node that holds
/// them is finished in turn: a parser takes a [`mark`](Builder::mark), builds the children, then
/// closes the node over everything since the mark.
pub struct Builder<K> {
    nodes: Vec<Raw<K>>,
    pending: Vec<u32>,
}

impl<K: Copy + PartialEq> Builder<K> {
    /// `filler` is the kind of the placeholder; `room` a guess at how many nodes there will be.
    pub fn new(filler: K, room: usize) -> Self {
        let mut nodes = Vec::with_capacity(room + 1);
        nodes.push(Raw {
            start: 0,
            end: 0,
            first: NONE,
            next: NONE,
            kind: filler,
            field: Field::None,
        });
        Builder {
            nodes,
            pending: Vec::with_capacity(64),
        }
    }

    pub fn mark(&self) -> usize {
        self.pending.len()
    }

    pub fn leaf(&mut self, kind: K, start: u32, end: u32) {
        self.close(kind, self.pending.len(), start, end);
    }

    /// Finishes a node of `kind` that holds every node finished since `mark`.
    pub fn close(&mut self, kind: K, mark: usize, start: u32, end: u32) {
        let mut next = NONE;
        for id in self.pending.drain(mark..).rev() {
            self.nodes[id as usize].next = next;
            next = id;
        }
        let id = self.nodes.len() as u32;
        self.nodes.push(Raw {
            start,
            end,
            first: next,
            next: NONE,
            kind,
            field: Field::None,
        });
        self.pending.push(id);
    }

    fn last(&mut self) -> Option<&mut Raw<K>> {
        let id = *self.pending.last()?;
        self.nodes.get_mut(id as usize)
    }

    /// Says what the node finished last is to the node that will hold it.
    pub fn field(&mut self, field: Field) {
        if let Some(n) = self.last() {
            n.field = field;
        }
    }

    /// The kind of the node finished last.
    pub fn last_kind(&self) -> Option<K> {
        let id = *self.pending.last()?;
        self.nodes.get(id as usize).map(|n| n.kind)
    }

    /// Gives the node finished last another kind, `inner` for its last child.
    pub fn retag(&mut self, kind: K, inner: Option<K>) {
        let Some(n) = self.last() else { return };
        n.kind = kind;
        let mut at = n.first;
        if let Some(inner) = inner {
            while at != NONE {
                let n = &mut self.nodes[at as usize];
                at = n.next;
                if at == NONE {
                    n.kind = inner;
                }
            }
        }
    }

    /// Gives the node finished last another kind; its first child is its `field`, and of the
    /// kind `of` says for the one it had.
    pub fn retag_first(&mut self, kind: K, field: Field, of: impl Fn(K) -> K) {
        let Some(n) = self.last() else { return };
        n.kind = kind;
        let first = n.first as usize;
        if first != NONE as usize {
            let n = &mut self.nodes[first];
            n.field = field;
            n.kind = of(n.kind);
        }
    }

    /// Forgets the nodes finished since `mark`: nothing reads them.
    pub fn forget(&mut self, mark: usize) {
        self.pending.truncate(mark);
    }

    pub fn save(&self) -> Saved {
        Saved {
            nodes: self.nodes.len(),
            pending: self.pending.len(),
        }
    }

    /// Goes back to where [`save`](Builder::save) was called. Only for a builder that has closed
    /// no node over an earlier mark since.
    pub fn restore(&mut self, to: Saved) {
        self.nodes.truncate(to.nodes);
        self.pending.truncate(to.pending);
    }

    /// The tree whose root is the node finished last.
    pub fn finish(self, text: &str, lines: Vec<u32>, comments: Vec<(u32, u32)>) -> Tree<'_, K> {
        Tree {
            text,
            root: self.pending.last().copied().unwrap_or(NONE),
            nodes: self.nodes,
            lines,
            comments,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_reads_back_as_it_was_built() {
        // (1) holds "ab" and "c"; the reading that also took "d" is undone.
        let mut b = Builder::new(' ', 4);
        let mark = b.mark();
        b.leaf('w', 0, 2);
        b.field(Field::Name);
        b.leaf('w', 3, 4);
        let saved = b.save();
        b.leaf('x', 5, 6);
        b.restore(saved);
        b.close('l', mark, 0, 4);
        let t = b.finish("ab\nc /* d */\n", vec![0, 3, 13], vec![(5, 12)]);
        let kids: Vec<_> = t.root().children().map(|n| (n.text(), n.line())).collect();
        assert_eq!(kids, [("ab", 1), ("c", 2)]);
        assert_eq!(t.root().get(Field::Name).map(Node::text), Some("ab"));
        assert!(t.root().get(Field::Body).is_none());
        assert_eq!(t.comments(3, 12), [(5, 12)]);
        assert!(t.comments(6, 12).is_empty());
        assert_eq!((t.line_count(), t.root().end_line()), (2, 2));
    }
}
