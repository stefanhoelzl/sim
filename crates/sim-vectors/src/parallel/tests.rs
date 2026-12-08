//! Each class on several threads: the results in the classes' order, each class once.

use super::*;

fn class(slug: &str) -> Class {
    Class::find(slug).expect("the slug names a class")
}

fn jobs(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).expect("the count is not zero")
}

/// The results come in the classes' order on one thread and on four, each class worked on once.
#[test]
fn the_results_are_in_the_classes_order() {
    let classes: Vec<Class> = ["add-immediate", "nop", "sev", "bkpt", "udf"]
        .map(class)
        .to_vec();
    for n in [1, 4] {
        let begun = Mutex::new(Vec::new());
        let got = each_class(&classes, jobs(n), &|i| {
            lock(&begun).push(i);
            classes[i].slug()
        });
        let want: Vec<String> = classes.iter().map(|c| c.slug()).collect();
        assert_eq!(got, want, "{n} threads");
        let mut begun = begun.into_inner().expect("the lock is not poisoned");
        begun.sort_unstable();
        assert_eq!(begun, [0, 1, 2, 3, 4]);
    }
}
