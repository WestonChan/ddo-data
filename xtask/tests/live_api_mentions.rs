use std::collections::BTreeSet;
use std::process::Command;

const HOST_ENDING: &str = concat!("fly", ".dev");
const ALLOWED: [(&str, &str); 2] = [
    (".github/workflows/deploy.yml", "the follower, deleted at switch-off"),
    ("docs/update-from-maetrim.md", "held until the import instructions move to the published database"),
];

fn address_problems(files: impl Iterator<Item = (String, Vec<u8>)>, allowed: &[(&str, &str)]) -> Vec<String> {
    let mut unused: BTreeSet<_> = allowed.iter().map(|(path, _)| *path).collect();
    let mut problems = Vec::new();
    for (path, contents) in files {
        if contents.contains(&0) {
            continue;
        }
        for (index, line) in String::from_utf8_lossy(&contents).lines().enumerate() {
            if !line.to_ascii_lowercase().contains(HOST_ENDING) {
                continue;
            }
            if !unused.remove(path.as_str()) {
                problems.push(format!("{path}:{}", index + 1));
            } else {
                break;
            }
        }
    }
    problems.extend(unused.into_iter().map(|path| format!("{path} no longer mentions the live API")));
    problems
}

#[test]
fn names_each_unexpected_line_and_each_unused_permission() {
    let files = [
        ("new.md".to_owned(), format!("one\n{HOST_ENDING}\n{}", HOST_ENDING.to_uppercase()).into_bytes()),
        ("old.md".to_owned(), Vec::new()),
    ];
    assert_eq!(
        address_problems(files.into_iter(), &[("old.md", "former address")]),
        ["new.md:2", "new.md:3", "old.md no longer mentions the live API"]
    );
}

#[test]
fn only_the_listed_files_mention_the_live_api() {
    let root = xtask::workspace_root();
    let listing = Command::new("git").args(["ls-files", "-z"]).current_dir(&root).output().unwrap();
    assert!(listing.status.success(), "{}", String::from_utf8_lossy(&listing.stderr));
    let paths = String::from_utf8(listing.stdout).unwrap();
    let files = paths.split_terminator('\0').map(|path| (path.to_owned(), std::fs::read(root.join(path)).unwrap()));
    let problems = address_problems(files, &ALLOWED);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
