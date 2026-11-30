//! Requires Linux user/mount/net namespaces, a test rootfs, and real ru-linux/apk-tools v3.
//! This test never silently skips or substitutes fake apk output / host-shell compilation.
use ru_linux_builder::{
    kernel::copy_tree,
    recipe::{self, parser},
    util,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("ru-linux-pipeline-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn cli(config: &Path, arguments: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ru-linux-builder"))
        .arg("--config")
        .arg(config)
        .args(arguments)
        .output()
        .unwrap()
}
fn ok(data: std::process::Output) -> String {
    assert!(
        data.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&data.stdout),
        String::from_utf8_lossy(&data.stderr)
    );
    String::from_utf8(data.stdout).unwrap()
}
#[test]
fn isolated_c_to_real_apkv3_repository_and_cache() {
    let apk = PathBuf::from(
        std::env::var_os("RULINUX_TEST_APK")
            .expect("set RULINUX_TEST_APK to a real ru-linux/apk-tools v3 binary; see README"),
    );
    let rootfs = PathBuf::from(
        std::env::var_os("RULINUX_TEST_ROOTFS")
            .expect("set RULINUX_TEST_ROOTFS to a provisioned test rootfs; see README"),
    );
    let temp = Temp::new();
    let root = &temp.0;
    let recipes = root.join("recipes");
    copy_tree(Path::new("tests/fixtures/recipes"), &recipes).unwrap();
    let source = root.join("source/hello-1.0.0");
    fs::create_dir_all(&source).unwrap();
    fs::copy("tests/fixtures/hello.c", source.join("hello.c")).unwrap();
    let archive = root.join("hello.tar");
    util::run(
        Command::new("tar")
            .arg("-cf")
            .arg(&archive)
            .arg("-C")
            .arg(root.join("source"))
            .arg("hello-1.0.0"),
    )
    .unwrap();
    let hash = util::hash_file(&archive).unwrap();
    let recipe_path = recipes.join("base/hello/recipe.toml");
    let old = fs::read_to_string(&recipe_path).unwrap();
    let canary = root.join("host-secret");
    fs::write(&canary, "host-only canary").unwrap();
    let recipe_text = old
        .replace(&"a".repeat(64), &hash)
        .replace(
            "[build]",
            "[dependencies]\nbuild=['support-virtual']\nruntime=['support']\n\n[build]",
        )
        .replace(
            "test ! -e /host-secret",
            &format!("test ! -e {}", util::quote(canary.to_str().unwrap())),
        )
        .replace(
            "test \"$JOBS\" -gt 0",
            "test -f /usr/share/support/marker\ntest \"$JOBS\" -gt 0",
        );
    fs::write(&recipe_path, recipe_text).unwrap();
    let support = recipes.join("base/support");
    fs::create_dir(&support).unwrap();
    fs::write(support.join("recipe.toml"), format!("[package]\nname='support'\nversion='1.0.0'\nrelease=1\ndescription='Dependency fixture'\nlicense='MIT'\nprovides=['support-virtual']\n[source]\nurl='https://github.com/ru-linux/builder/archive/test-fixture.tar'\nsha256='{hash}'\n[build]\nsystem='custom'\nprofile='server-v3'\ninstall=['mkdir -p \"$DESTDIR/usr/share/support\"; printf marker > \"$DESTDIR/usr/share/support/marker\"']\n")).unwrap();
    let cache = root.join("cache");
    fs::create_dir_all(cache.join("sources")).unwrap();
    fs::copy(
        &archive,
        cache.join("sources").join(format!("sha256-{hash}")),
    )
    .unwrap();
    let repository = root.join("repository");
    let work = root.join("work");
    let config = root.join("builder.toml");
    fs::write(
        &config,
        format!(
            "recipes={recipes:?}\ncache={cache:?}\nwork={work:?}\noutput={repository:?}\nrootfs={rootfs:?}\napk={apk:?}\njobs=2\n"
        ),
    )
    .unwrap();
    assert!(ok(cli(&config, &["validate"])).contains("Validated 2 recipes, 2 profiles"));
    ok(cli(&config, &["build", "hello"]));
    let package = repository.join("hello-1.0.0-r1.apk");
    let docs = repository.join("hello-doc-1.0.0-r1.apk");
    assert!(package.is_file());
    assert!(docs.is_file());
    util::run(
        Command::new(&apk)
            .args(["verify", "--allow-untrusted"])
            .arg(&package)
            .arg(&docs),
    )
    .unwrap();
    let metadata = util::output(Command::new(&apk).arg("adbdump").arg(&package)).unwrap();
    assert!(metadata.contains("name: hello"));
    assert!(metadata.contains("hello-virtual"));
    assert!(metadata.contains("user: root"));
    assert!(!metadata.contains("name: readme"));
    let index = repository.join("Packages.adb");
    let index_data = util::output(Command::new(&apk).arg("adbdump").arg(&index)).unwrap();
    assert!(index_data.contains("name: hello"));
    assert!(index_data.contains("name: hello-doc"));
    let extracted = root.join("extracted");
    fs::create_dir(&extracted).unwrap();
    util::run(
        Command::new(&apk)
            .args([
                "extract",
                "--allow-untrusted",
                "--no-chown",
                "--destination",
            ])
            .arg(&extracted)
            .arg(&package),
    )
    .unwrap();
    assert_eq!(
        util::output(&mut Command::new(extracted.join("usr/bin/hello"))).unwrap(),
        "Hello ru-linux"
    );
    assert!(!extracted.join("usr/share/hello/readme").exists());
    // Install from the generated index with actual dependency resolution and versioned provides.
    let installed = root.join("installed");
    fs::create_dir(&installed).unwrap();
    util::run(
        Command::new("unshare")
            .args(["--user", "--map-root-user"])
            .arg(&apk)
            .arg("--root")
            .arg(&installed)
            .args([
                "--allow-untrusted",
                "--no-network",
                "--no-scripts",
                "--initdb",
                "--repository",
            ])
            .arg(&index)
            .args(["add", "hello-virtual", "hello-doc"]),
    )
    .unwrap();
    assert!(installed.join("usr/share/support/marker").is_file());
    assert!(installed.join("usr/bin/hello").is_file());
    assert!(installed.join("usr/share/hello/readme").is_file());
    assert!(ok(cli(&config, &["build", "hello"])).contains("Cached hello"));
    let forced = ok(cli(&config, &["build", "hello", "--force"]));
    assert!(!forced.contains("Cached hello"));
    assert!(!forced.contains("Cached support"));
    // Patch/local-recipe bytes invalidate the stamp even when recipe.toml is unchanged.
    fs::write(recipes.join("base/hello/extra.config"), "changed\n").unwrap();
    assert!(!ok(cli(&config, &["build", "hello"])).contains("Cached hello"));
    // A dependency recipe or patch change invalidates dependent package stamps transitively.
    fs::write(support.join("extra.config"), "dependency changed\n").unwrap();
    let rebuilt = ok(cli(&config, &["build", "hello"]));
    assert!(!rebuilt.contains("Cached hello"));
    assert!(!rebuilt.contains("Cached support"));
    // Truncated output is never accepted as a warm-cache hit.
    fs::write(&package, b"corrupt").unwrap();
    assert!(!ok(cli(&config, &["build", "hello"])).contains("Cached hello"));
    ok(cli(&config, &["build", "hello", "--variant", "test"]));
    assert!(repository.join("hello-test-1.0.0-r1.apk").exists());
    ok(cli(&config, &["clean"]));
    assert!(!work.join("hello").exists());
    assert!(package.exists());
}
#[test]
fn profiles_inheritance_flags_disable_and_providers() {
    let profiles = parser::profiles(Path::new("tests/fixtures/recipes/profiles")).unwrap();
    let recipes = parser::recipes(Path::new("tests/fixtures/recipes")).unwrap();
    let r = &recipes[0];
    let env = profiles["native"].environment(r, None).unwrap();
    assert!(env["CFLAGS"].contains("-march=native"));
    assert!(!env["CFLAGS"].contains("x86-64-v3"));
    assert!(env["CFLAGS"].contains("-O3"));
    assert!(env["CXXFLAGS"].contains("-march=native"));
    let mut altered = r.clone();
    altered.data["build"].as_table_mut().unwrap().insert(
        "flags_disable".into(),
        toml::Value::Array(vec![toml::Value::String("lto".into())]),
    );
    assert!(
        !profiles["server-v3"].environment(&altered, None).unwrap()["CFLAGS"].contains("-flto")
    );
    let graph = recipe::graph::Graph::new(&recipes).unwrap();
    for name in ["hello", "hello-virtual", "hello-doc", "hello-test"] {
        assert_eq!(graph.order(Some(name)).unwrap(), [0]);
    }
}
