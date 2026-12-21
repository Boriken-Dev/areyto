//! `areyto certificate`: a fingerprint pinned to an account from the command line, listed, and removed one at a time
//! or all at once; what it refuses says why.

mod support;

use std::process::{Command, Output};

/// `areyto` over one state folder.
struct Areyto(support::Folder);

impl Areyto {
    fn new(name: &str) -> Areyto {
        let folder = support::Folder::new(name);
        folder.file("areyto.cfg", b"[server]\nstate_dir = \"state\"\n");
        Areyto(folder)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_areyto"))
            .arg("--config")
            .arg(self.0.0.join("areyto.cfg"))
            .args(args)
            .env_remove("AREYTO_CONFIG")
            .output()
            .expect("areyto")
    }

    /// Standard output of a command that succeeds.
    fn prints(&self, args: &[&str]) -> String {
        let done = self.run(args);
        let why = String::from_utf8_lossy(&done.stderr).into_owned();
        assert!(done.status.success(), "{args:?}: {why}");
        String::from_utf8(done.stdout).expect("UTF-8")
    }

    /// Standard error of a command that fails.
    fn refuses(&self, args: &[&str]) -> String {
        let done = self.run(args);
        assert!(!done.status.success(), "{args:?} is refused");
        String::from_utf8_lossy(&done.stderr).into_owned()
    }
}

#[test]
fn a_certificate_is_pinned_listed_and_removed() {
    let areyto = Areyto::new("certificate-command");
    let [one, two] = ["11", "22"].map(|byte| format!("sha256:{}", byte.repeat(32)));
    areyto.prints(&["key", "ana"]);
    areyto.prints(&["key", "ben"]);
    for (name, pin) in [("ana", &one), ("ana", &two)] {
        assert_eq!(areyto.prints(&["certificate", name, "--pin", pin]), "");
    }
    let taken = areyto.refuses(&["certificate", "ben", "--pin", &one]);
    assert!(taken.contains("another account"), "{taken}");
    let nobody = areyto.refuses(&["certificate", "eva", "--pin", &one]);
    assert!(nobody.contains("no account named `eva`"), "{nobody}");
    let shapeless = areyto.refuses(&["certificate", "ana", "--pin", "12"]);
    assert!(shapeless.contains("64 hexadecimal"), "{shapeless}");

    let all = format!("ana\t{one}\nana\t{two}\n");
    assert_eq!(areyto.prints(&["certificate", "--list"]), all);
    assert_eq!(areyto.prints(&["certificate", "--list", "ana"]), all);
    assert_eq!(areyto.prints(&["certificate", "--list", "ben"]), "");
    assert_eq!(areyto.prints(&["certificate", "--waiting"]), "");

    areyto.prints(&["certificate", "--remove", "ana", &one]);
    let left = format!("ana\t{two}\n");
    assert_eq!(areyto.prints(&["certificate", "--list"]), left);
    areyto.refuses(&["certificate", "--remove", "ana", &one]);
    areyto.prints(&["certificate", "--remove", "ana"]);
    assert_eq!(areyto.prints(&["certificate", "--list"]), "");
    areyto.refuses(&["certificate", "--remove", "ana"]);

    for shape in [
        &["certificate"][..],
        &["certificate", "ana"],
        &["certificate", "--pin", &one],
        &["certificate", "--list", "--waiting"],
    ] {
        areyto.refuses(shape);
    }
}
