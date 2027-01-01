//! End-to-end: launching apps, their logs, and the window stack.

mod support;

use test_client::pattern;
use wayai_core::{AppId, AppStatus, CommandError};

fn exited(code: i32) -> AppStatus {
    AppStatus::Exited {
        code: Some(code),
        signal: None,
    }
}

#[test]
fn launched_app_draws_and_is_listed_as_visible() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();

    let launched = support::launch(handle, support::test_client_spec()).unwrap();
    assert_eq!(launched.id, AppId::new(1));
    assert_eq!(launched.status, AppStatus::Running);

    support::wait_for_screenshot(handle, |shot| shot.pixel(0, 0) == Some(pattern::TOP_LEFT));
    let app = support::wait_for_app(handle, launched.id, |app| app.visible);
    assert_eq!(app.title.as_deref(), Some("wayai test-client"));
    assert_eq!(app.size, Some((320, 200)));
    assert_eq!(app.pid, launched.pid);
}

#[test]
fn logs_and_exit_code_survive_a_crash() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();

    let script = "echo starting; echo 'panicked at src/main.rs:3' >&2; exit 101";
    let app = support::launch(handle, support::shell(script)).unwrap();

    let logs = support::wait_for_exit(handle, app.id);
    assert_eq!(logs.status, exited(101));
    assert_eq!(logs.stdout, "starting\n");
    assert_eq!(logs.stderr, "panicked at src/main.rs:3\n");
}

#[test]
fn launch_applies_args_env_and_cwd_and_hides_the_host_display() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();

    let mut spec = support::shell(r#"echo "$1 $GREETING $(pwd) ${DISPLAY-unset}""#);
    spec.args.extend(["sh".to_owned(), "arg".to_owned()]);
    spec.env.push(("GREETING".to_owned(), "hello".to_owned()));
    spec.cwd = Some("/".into());
    let app = support::launch(handle, spec).unwrap();

    let logs = support::wait_for_exit(handle, app.id);
    assert_eq!(logs.status, exited(0));
    assert_eq!(logs.stdout, "arg hello / unset\n");
}

#[test]
fn kill_stops_the_app_and_its_window_disappears() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let app = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, app.id, |app| app.visible);

    let killed = support::kill(handle, app.id).unwrap();

    assert!(matches!(
        killed.status,
        AppStatus::Exited {
            signal: Some(_),
            ..
        }
    ));
    support::wait_for_screenshot(handle, |shot| shot.pixel(0, 0) == Some([0, 0, 0, 255]));
}

#[test]
fn shutdown_escalates_when_sigterm_is_ignored() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();
    let app = support::launch(
        handle,
        support::shell("trap '' TERM; echo ready; exec sleep 30"),
    )
    .unwrap();
    support::wait_for_app(handle, app.id, |_| {
        support::logs(handle, app.id).unwrap().stdout == "ready\n"
    });
    compositor.shutdown().unwrap();
    let process = std::path::PathBuf::from(format!("/proc/{}", app.pid));
    let deadline = std::time::Instant::now() + support::TIMEOUT;
    while process.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "app survived shutdown"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn kill_escalates_when_sigterm_is_ignored() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();
    let script = "trap '' TERM; echo ready; while true; do sleep 0.05; done";
    let app = support::launch(handle, support::shell(script)).unwrap();
    // Wait until the trap is installed before killing.
    support::wait_for_app(handle, app.id, |_| {
        support::logs(handle, app.id).unwrap().stdout == "ready\n"
    });

    let killed = support::kill(handle, app.id).unwrap();

    assert!(matches!(
        killed.status,
        AppStatus::Exited {
            signal: Some(9),
            ..
        }
    ));
}

#[test]
fn kill_stops_a_child_that_outlives_the_group_leader() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();
    let script = "(trap '' TERM; echo ready; exec sleep 8) & echo $!; wait";
    let app = support::launch(handle, support::shell(script)).unwrap();
    support::wait_for_app(handle, app.id, |_| {
        support::logs(handle, app.id)
            .unwrap()
            .stdout
            .lines()
            .count()
            == 2
    });
    let child = support::logs(handle, app.id)
        .unwrap()
        .stdout
        .lines()
        .find_map(|line| line.parse::<u32>().ok())
        .unwrap();
    support::kill(handle, app.id).unwrap();
    compositor.shutdown().unwrap();

    // An orphaned zombie can remain in /proc briefly until its new parent reaps it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while let Ok(stat) = std::fs::read_to_string(format!("/proc/{child}/stat")) {
        if stat.contains(") Z ") {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "child survived kill");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn restart_keeps_the_id_and_starts_fresh() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();
    let app = support::launch(handle, support::shell("echo run; exec sleep 30")).unwrap();
    support::wait_for_app(handle, app.id, |_| {
        support::logs(handle, app.id).unwrap().stdout == "run\n"
    });

    let restarted = support::restart(handle, app.id).unwrap();

    assert_eq!(restarted.id, app.id);
    assert_eq!(restarted.status, AppStatus::Running);
    assert_ne!(restarted.pid, app.pid);
    assert_eq!(support::list_apps(handle).len(), 1);
    support::kill(handle, app.id).unwrap();
}

#[test]
fn restart_of_an_exited_app_relaunches_it() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();
    let app = support::launch(handle, support::shell("echo once; exit 3")).unwrap();
    support::wait_for_exit(handle, app.id);

    let restarted = support::restart(handle, app.id).unwrap();

    assert_eq!(restarted.id, app.id);
    let logs = support::wait_for_exit(handle, app.id);
    assert_eq!(logs.status, exited(3));
    assert_eq!(logs.stdout, "once\n", "a restart starts with fresh logs");
}

#[test]
fn exited_apps_leave_the_list_but_keep_their_logs() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();
    let crashed = support::launch(handle, support::shell("echo boom >&2; exit 1")).unwrap();
    let running = support::launch(handle, support::shell("exec sleep 30")).unwrap();

    let logs = support::wait_for_exit(handle, crashed.id);

    assert_eq!(logs.stderr, "boom\n");
    let listed: Vec<AppId> = support::list_apps(handle)
        .iter()
        .map(|app| app.id)
        .collect();
    assert_eq!(listed, [running.id]);
    support::kill(handle, running.id).unwrap();
}

#[test]
fn only_the_most_recent_exited_apps_are_kept() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();

    // One more exit than wayai keeps (16), so the first app is forgotten. Each app exits
    // before the next starts, so the exit order is the launch order.
    let ids: Vec<AppId> = (0..17)
        .map(|_| {
            let id = support::launch(handle, support::shell("true")).unwrap().id;
            support::wait_for_exit(handle, id);
            id
        })
        .collect();
    let first = support::wait_for_logs_gone(handle, ids[0]);

    assert_eq!(first, CommandError::UnknownApp(ids[0]));
    assert!(support::logs(handle, ids[1]).is_ok());
}

#[test]
fn newest_app_is_on_top_and_the_previous_one_returns_after_kill() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let first = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, first.id, |app| app.visible);

    let second = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, second.id, |app| app.visible);
    let apps = support::list_apps(handle);
    assert!(
        !apps[0].visible,
        "only the newest app is visible: {apps:#?}"
    );

    support::kill(handle, second.id).unwrap();
    support::wait_for_app(handle, first.id, |app| app.visible);
}

#[test]
fn reports_unknown_apps_and_failed_spawns() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();

    let missing = support::launch(handle, support::spec("/nonexistent/wayai-app", &[]));
    let unknown = support::logs(handle, AppId::new(42));

    assert!(matches!(missing, Err(CommandError::SpawnFailed { .. })));
    assert_eq!(unknown, Err(CommandError::UnknownApp(AppId::new(42))));
    assert!(support::list_apps(handle).is_empty());
}

#[test]
fn unsuccessful_switch_does_not_promote_a_background_app() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let front = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, front.id, |a| a.visible);
    let mut spec = support::spec(
        "sh",
        &[
            "-c",
            "sleep 0.25; exec \"$0\"",
            env!("CARGO_BIN_EXE_test-client"),
        ],
    );
    spec.background = true;
    let back = support::launch(handle, spec).unwrap();
    assert_eq!(
        support::switch_to(handle, back.id).unwrap_err(),
        CommandError::AppHasNoWindow(back.id)
    );
    let ready = support::wait_for_app(handle, back.id, |a| a.size.is_some());
    assert!(!ready.visible);
}

#[test]
fn background_launch_keeps_the_visible_app_until_switched_to() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let front = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, front.id, |app| app.visible);

    let mut spec = support::test_client_spec();
    spec.background = true;
    let back = support::launch(handle, spec).unwrap();
    support::app_events_until(handle, back.id, |e| {
        matches!(e, test_client::event::ClientEvent::Drew { .. })
    });

    let apps = support::list_apps(handle);
    let visible: Vec<AppId> = apps.iter().filter(|a| a.visible).map(|a| a.id).collect();
    assert_eq!(
        visible,
        [front.id],
        "the background app took the screen: {apps:#?}"
    );

    let switched = support::switch_to(handle, back.id).unwrap();
    assert!(switched.visible);
    support::wait_for_app(handle, front.id, |app| !app.visible);

    let switched_back = support::switch_to(handle, front.id).unwrap();
    assert!(switched_back.visible);
}

#[test]
fn switch_to_explains_what_it_cannot_do() {
    let compositor = support::compositor(64, 48);
    let handle = compositor.handle();
    let windowless = support::launch(handle, support::shell("exec sleep 30")).unwrap();
    let exited = support::launch(handle, support::shell("exit 0")).unwrap();
    support::wait_for_exit(handle, exited.id);

    assert_eq!(
        support::switch_to(handle, windowless.id),
        Err(CommandError::AppHasNoWindow(windowless.id))
    );
    assert_eq!(
        support::switch_to(handle, exited.id),
        Err(CommandError::AppNotRunning(exited.id))
    );
    assert_eq!(
        support::switch_to(handle, AppId::new(99)),
        Err(CommandError::UnknownApp(AppId::new(99)))
    );
    support::kill(handle, windowless.id).unwrap();
}
