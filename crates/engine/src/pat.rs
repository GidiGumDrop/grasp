//! Term patterns: matching stored terms against them, and building terms from them.

use crate::store::{Id, Term, Terms};
use crate::syntax::Arith;

/// A term pattern. Variables are slots in the environment.
#[derive(Clone, Debug, PartialEq)]
pub enum Pat {
    Any,
    Id(Id),
    Var(usize),
    Fun(Box<str>, Vec<Pat>),
    /// Integer arithmetic. Undefined (a non-integer operand, division by zero) fails the match,
    /// which drops the rule instance, as in clingo.
    Arith(Arith, Box<Pat>, Box<Pat>),
}

pub type Env = Vec<Id>;
pub const UNSET: Id = Id::MAX;

/// Arithmetic was undefined: the rule instance does not exist.
pub struct Undefined;

impl Pat {
    pub fn has_arith(&self) -> bool {
        match self {
            Pat::Arith(..) => true,
            Pat::Fun(_, xs) => xs.iter().any(Pat::has_arith),
            _ => false,
        }
    }

    /// Every variable in it is known, so it denotes one term.
    pub fn bound(&self, known: &[bool]) -> bool {
        match self {
            Pat::Any => false,
            Pat::Id(_) => true,
            Pat::Var(v) => known[*v],
            Pat::Fun(_, xs) => xs.iter().all(|x| x.bound(known)),
            Pat::Arith(_, a, b) => a.bound(known) && b.bound(known),
        }
    }

    /// Mark what matching binds, in the order `unify` matches. False if arithmetic would be
    /// evaluated before its variables are known; `known` is then partly updated, so pass a copy.
    pub fn binds(&self, known: &mut [bool]) -> bool {
        match self {
            Pat::Any | Pat::Id(_) => true,
            Pat::Var(v) => {
                known[*v] = true;
                true
            }
            Pat::Fun(_, xs) => {
                let (plain, arith): (Vec<_>, Vec<_>) = xs.iter().partition(|x| !x.has_arith());
                plain.into_iter().for_each(|x| _ = x.binds(known));
                arith.into_iter().all(|x| x.binds(known))
            }
            Pat::Arith(..) => self.bound(known),
        }
    }

    /// Match a term, binding unset variables; bindings are recorded in `trail`. Arguments
    /// without arithmetic are matched first, so arithmetic sees the variables they bind.
    pub fn unify(&self, id: Id, terms: &mut Terms, env: &mut Env, trail: &mut Vec<usize>) -> bool {
        match self {
            Pat::Any => true,
            Pat::Id(x) => *x == id,
            Pat::Var(v) if env[*v] == UNSET => {
                env[*v] = id;
                trail.push(*v);
                true
            }
            Pat::Var(v) => env[*v] == id,
            Pat::Fun(f, xs) => {
                let mut made = [0; 3];
                match terms.get(id) {
                    Term::Fun(g, ys) if **f == *g && xs.len() == ys.len() => {}
                    Term::At(p, l, s) if **f == *"at" && xs.len() == 3 => {
                        let mut int = |n: u32| terms.intern_int(n.into());
                        made = [p, int(l), int(s)];
                    }
                    _ => return false,
                }
                let mut all = |arith: bool| {
                    xs.iter().enumerate().all(|(i, x)| {
                        let arg = |terms: &Terms| match terms.get(id) {
                            Term::Fun(_, ys) => ys[i],
                            _ => made[i],
                        };
                        x.has_arith() != arith || x.unify(arg(terms), terms, env, trail)
                    })
                };
                all(false) && all(true)
            }
            Pat::Arith(..) => {
                matches!((self.eval(terms, env), terms.get(id)), (Some(n), Term::Int(m)) if n == m)
            }
        }
    }

    /// The integer a bound pattern denotes, or None if it is not one.
    fn eval(&self, terms: &Terms, env: &Env) -> Option<i64> {
        let int = |id: Id| match terms.get(id) {
            Term::Int(n) => Some(n),
            _ => None,
        };
        match self {
            Pat::Id(x) => int(*x),
            Pat::Var(v) => int(env[*v]),
            Pat::Arith(op, a, b) => arith(*op, a.eval(terms, env)?, b.eval(terms, env)?),
            Pat::Any | Pat::Fun(..) => None,
        }
    }

    /// The id of a bound pattern: None if that term was never made (so no row holds it).
    pub fn lookup(&self, terms: &Terms, env: &Env) -> Result<Option<Id>, Undefined> {
        Ok(match self {
            Pat::Any => unreachable!("only bound patterns are looked up"),
            Pat::Id(x) => Some(*x),
            Pat::Var(v) => Some(env[*v]),
            Pat::Fun(f, xs) => {
                // Every argument is evaluated: undefined anywhere drops the instance.
                let ids = xs
                    .iter()
                    .map(|x| x.lookup(terms, env))
                    .collect::<Result<Vec<_>, _>>()?;
                match ids.into_iter().collect::<Option<Box<[Id]>>>() {
                    Some(ids) => terms.find(Term::Fun(f, &ids)),
                    None => None,
                }
            }
            Pat::Arith(..) => terms.find(Term::Int(self.eval(terms, env).ok_or(Undefined)?)),
        })
    }

    /// The term a bound pattern denotes, made if new; None if its arithmetic is undefined.
    pub fn build(&self, terms: &mut Terms, env: &Env) -> Option<Id> {
        match self {
            Pat::Any => unreachable!("rejected when the rule was compiled"),
            Pat::Id(x) => Some(*x),
            Pat::Var(v) => Some(env[*v]),
            Pat::Fun(f, xs) => {
                let ids = xs
                    .iter()
                    .map(|x| x.build(terms, env))
                    .collect::<Option<Vec<Id>>>()?;
                Some(terms.intern_fun(f, &ids))
            }
            Pat::Arith(..) => {
                let n = self.eval(terms, env)?;
                Some(terms.intern_int(n))
            }
        }
    }
}

/// Columns in the order they are matched: those without arithmetic first.
pub fn order(args: &[Pat]) -> Vec<usize> {
    let mut cols: Vec<usize> = (0..args.len()).collect();
    cols.sort_by_key(|&c| args[c].has_arith());
    cols
}

/// clingo's arithmetic on 32-bit integers, wrapping on overflow. None where it is undefined.
pub fn arith(op: Arith, a: i64, b: i64) -> Option<i64> {
    let (a, b) = (a as i32, b as i32);
    let n = match op {
        Arith::Add => a.wrapping_add(b),
        Arith::Sub => a.wrapping_sub(b),
        Arith::Mul => a.wrapping_mul(b),
        Arith::Div if b == 0 => return None,
        Arith::Div => a.wrapping_div(b),
        Arith::Mod if b == 0 => return None,
        Arith::Mod => a.wrapping_rem(b),
        Arith::Pow if b < 0 && a == 0 => return None,
        Arith::Pow if b < 0 && a == 1 => 1,
        Arith::Pow if b < 0 && a == -1 => {
            if b.rem_euclid(2) == 0 {
                1
            } else {
                -1
            }
        }
        Arith::Pow if b < 0 => 0,
        Arith::Pow => a.wrapping_pow(b as u32),
    };
    Some(n.into())
}
