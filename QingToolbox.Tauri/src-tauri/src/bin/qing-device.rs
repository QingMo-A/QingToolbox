mod qing_device_adb;

fn main() -> std::process::ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() || args == ["--help"] {
        println!("qing-device schema\nqing-device list\nqing-device <paired-id> <method> [argument]\nqing-device adb <discover|list|pair|connect|info|install|open> [arguments]\nUse the schema for exact arguments. Pairing expects the phone's code on stdin.");
        return std::process::ExitCode::SUCCESS;
    }
    let result = if args[0] == "adb" {
        Ok(qing_device_adb::run(&args[1..]))
    } else {
        qingtoolbox_tauri_lib::device_command_cli(&args).map(|mut value| {
            if args == ["schema"] {
                value["localWirelessAdb"] = qing_device_adb::schema();
            }
            value
        })
    };
    match result {
        Ok(result) => {
            println!("{result}");
            if result.get("error").is_some_and(|error| !error.is_null()) {
                std::process::ExitCode::FAILURE
            } else {
                std::process::ExitCode::SUCCESS
            }
        }
        Err(error) => {
            println!(
                "{}",
                serde_json::json!({"error":"local_request_failed","message":error})
            );
            std::process::ExitCode::FAILURE
        }
    }
}
