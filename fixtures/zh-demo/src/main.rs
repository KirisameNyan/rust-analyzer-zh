// 验收用夹具：每一行都故意留一个能被 rust-analyzer 报出的问题。
// 不要"修好"这个文件——它是验收基准。

fn type_mismatch() {
    let x: u32 = "中文"; // E0308 expected `u32`, found `&str`
    let _ = x;
}

fn unused_and_mut() {
    let unused_variable = 1; // unused variable
    let mut never_mutated = 2; // variable does not need to be mutable
    let _ = never_mutated;
}

fn unresolved() {
    let _ = does_not_exist(); // unresolved function
    let _ = std::collections::NotAType; // unresolved module/type
}

fn moved_value() {
    let s = String::from("hello");
    let t = s;
    println!("{}", s); // E0382 use of moved value
    println!("{}", t);
}

fn borrow_conflict(v: &mut Vec<u32>) {
    let first = &v[0];
    let second = &v[1];
    v.push(9); // E0502 cannot borrow as mutable
    println!("{} {}", first, second);
}

fn nonexhaustive(x: Option<u8>) -> u8 {
    match x {
        Some(v) => v,
    } // non-exhaustive match: `None` not covered
}

fn wrong_arity() {
    fn takes_two(_a: u8, _b: u8) {}
    takes_two(1); // this function takes 2 arguments
}

mod inner {
    pub struct Inner {
        hidden: u8,
    }
    impl Inner {
        pub fn new(hidden: u8) -> Self {
            Inner { hidden }
        }
    }
}

fn private_field() {
    let i = inner::Inner::new(1);
    let _ = i.hidden; // E0616 field is private
}

fn main() {
    type_mismatch();
    unused_and_mut();
    unresolved();
    moved_value();
    let mut v = vec![1, 2, 3];
    borrow_conflict(&mut v);
    let _ = nonexhaustive(None);
    wrong_arity();
    private_field();
}
