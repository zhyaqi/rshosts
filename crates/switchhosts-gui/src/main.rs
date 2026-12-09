#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod highlight;
mod theme;

use std::path::PathBuf;

use switchhosts_core::{
    apply_system_hosts, elevated_write_from_payload, fetch_remote_hosts, find_node_mut,
    set_node_enabled, DataPaths, Storage,
};

fn main() {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    apply_data_dir_argument(&mut args);

    if let Some(index) = args.iter().position(|arg| arg == "--elevated-write") {
        let Some(payload) = args.get(index + 1).map(PathBuf::from) else {
            eprintln!("--elevated-write requires a payload path");
            std::process::exit(2);
        };
        match elevated_write_from_payload(&payload) {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
    }

    if !args.is_empty() {
        if let Err(error) = run_cli(&args) {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
        return;
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/taskbar.png")).ok();
    let persistence_path = DataPaths::default_location()
        .ok()
        .map(|paths| paths.root.join("ui-state-v2.ron"));
    let window_size = std::env::var("SWH_WINDOW_SIZE")
        .ok()
        .and_then(|value| {
            let (width, height) = value.split_once('x')?;
            Some([width.parse::<f32>().ok()?, height.parse::<f32>().ok()?])
        })
        .unwrap_or([1000.0, 680.0]);
    let options = eframe::NativeOptions {
        persist_window: false,
        persistence_path,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("RsHosts")
            .with_decorations(false)
            .with_clamp_size_to_monitor_size(true)
            .with_position([0.0, 0.0])
            .with_inner_size(window_size)
            .with_min_inner_size([760.0, 520.0])
            .with_icon(icon.unwrap_or_default()),
        ..Default::default()
    };
    if let Err(error) = eframe::run_native(
        "RsHosts",
        options,
        Box::new(|cc| Ok(Box::new(app::SwitchHostsApp::new(cc)))),
    ) {
        eprintln!("failed to run RsHosts: {error}");
    }
}

fn apply_data_dir_argument(args: &mut Vec<String>) {
    let Some(index) = args.iter().position(|arg| arg == "--data-dir") else {
        return;
    };
    if let Some(path) = args.get(index + 1).cloned() {
        std::env::set_var("SWH_DATA_DIR", path);
        args.drain(index..=index + 1);
    }
}

fn run_cli(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let storage = Storage::open_default()?;
    let mut dataset = storage.load_dataset()?;
    let command = args[0].as_str();
    match command {
        "--list" => {
            println!("{}", serde_json::to_string_pretty(&dataset.nodes)?);
        }
        "--apply" => {
            let content = storage.aggregate(&dataset)?;
            let outcome = apply_system_hosts(
                &content,
                dataset.settings.write_mode,
                Some(&storage.paths.history_dir),
                dataset.settings.history_limit,
            )?;
            println!(
                "{}",
                if outcome.changed {
                    if outcome.elevated {
                        "系统 hosts 已更新（管理员授权）"
                    } else {
                        "系统 hosts 已更新"
                    }
                } else {
                    "系统 hosts 已是最新状态"
                }
            );
        }
        "--export" => {
            let destination = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("switchhosts-backup.json"));
            storage.export(&dataset, &destination)?;
            println!("已导出到 {}", destination.display());
        }
        "--enable" | "--disable" => {
            let id = args.get(1).ok_or("--enable/--disable requires a node id")?;
            set_node_enabled(
                &mut dataset.nodes,
                id,
                command == "--enable",
                dataset.settings.single_choice,
            )?;
            storage.save_dataset(&dataset)?;
            println!("已更新节点 {id}");
        }
        "--refresh-all" => {
            let ids = dataset
                .all_nodes()
                .into_iter()
                .filter(|node| node.remote_url().is_some())
                .map(|node| node.id.clone())
                .collect::<Vec<_>>();
            for id in ids {
                refresh_cli_node(&storage, &mut dataset, &id)?;
            }
            if args.iter().any(|arg| arg == "--apply") {
                let content = storage.aggregate(&dataset)?;
                apply_system_hosts(
                    &content,
                    dataset.settings.write_mode,
                    Some(&storage.paths.history_dir),
                    dataset.settings.history_limit,
                )?;
            }
        }
        "--help" | "-h" => {
            print_help();
        }
        _ => {
            print_help();
            return Err(format!("unknown command: {command}").into());
        }
    }
    Ok(())
}

fn refresh_cli_node(
    storage: &Storage,
    dataset: &mut switchhosts_core::Dataset,
    id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let url = dataset
        .all_nodes()
        .into_iter()
        .find(|node| node.id == id)
        .and_then(|node| node.remote_url())
        .unwrap_or_default()
        .to_string();
    match fetch_remote_hosts(&url) {
        Ok(content) => {
            storage.write_entry(id, &content)?;
            if let Some(node) = find_node_mut(&mut dataset.nodes, id) {
                node.update_remote_success(
                    &chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    chrono::Local::now().timestamp_millis(),
                );
            }
            storage.save_dataset(dataset)?;
            println!("已刷新 {id}");
        }
        Err(error) => {
            if let Some(node) = find_node_mut(&mut dataset.nodes, id) {
                node.update_remote_error(error.to_string());
            }
            storage.save_dataset(dataset)?;
            eprintln!("刷新 {id} 失败: {error}");
        }
    }
    Ok(())
}

fn print_help() {
    println!(
        "RsHosts\n\
         \n\
         GUI (default): rshosts\n\
         rshosts --data-dir PATH --list\n\
         rshosts --data-dir PATH --apply\n\
         rshosts --data-dir PATH --enable ID\n\
         rshosts --data-dir PATH --disable ID\n\
         rshosts --data-dir PATH --export FILE\n\
         rshosts --data-dir PATH --refresh-all [--apply]"
    );
}
