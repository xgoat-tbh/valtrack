#[allow(dead_code)]
#[path = "../models.rs"]
mod models;
#[allow(dead_code)]
#[path = "../updater.rs"]
mod updater;
#[allow(dead_code)]
#[path = "../licensing.rs"]
mod licensing;

use licensing::{
    LicensePayload, create_signed_token, decode_hex, encode_hex, get_device_id,
    p256_generate_keypair,
};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn arg_val(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("help");
    let secrets_dir = Path::new("secrets");
    let priv_path = secrets_dir.join("p256_private.hex");
    let pub_path = secrets_dir.join("p256_public.hex");

    match cmd {
        "init" => {
            let force = args.iter().any(|a| a == "--force");
            if priv_path.exists() && !force {
                let pub_hex = fs::read_to_string(&pub_path).unwrap_or_default();
                println!("Keypair already exists in secrets/ (pass --force to rotate).");
                println!("PUBKEY_HEX={}", pub_hex.trim());
                return;
            }
            let (priv_blob, pub_xy) = p256_generate_keypair().expect("generate P-256 keypair");
            fs::create_dir_all(secrets_dir).expect("create secrets dir");
            let priv_hex = encode_hex(&priv_blob);
            let pub_hex = encode_hex(&pub_xy);
            fs::write(&priv_path, format!("{priv_hex}\n")).expect("write private key");
            fs::write(&pub_path, format!("{pub_hex}\n")).expect("write public key");
            println!("Generated ECDSA P-256 keypair in secrets/ (gitignored).");
            println!("Keep secrets/p256_private.hex ONLY on your website server!");
            println!("PUBKEY_HEX={pub_hex}");
        }
        "hwid" => {
            println!("THIS_PC_DEVICE_ID={}", get_device_id());
        }
        "mint" => {
            let priv_hex = fs::read_to_string(&priv_path)
                .expect("Run `valtrack-keygen init` first to generate secrets/p256_private.hex");
            let priv_blob = decode_hex(&priv_hex).expect("valid private key hex");

            let email = arg_val(&args, "--email").unwrap_or_else(|| "owner@valtrack.gg".into());
            let plan = arg_val(&args, "--plan").unwrap_or_else(|| "lifetime".into());
            let days: u64 = arg_val(&args, "--days")
                .and_then(|s| s.parse().ok())
                .unwrap_or(if plan == "lifetime" { 3650 } else { 30 });
            let device = arg_val(&args, "--device");
            let now = unix_now();
            let payload = LicensePayload {
                ver: 1,
                token_id: format!("vt-{now}"),
                email,
                plan,
                exp_unix: now + days * 86_400,
                issued_unix: now,
                bound_device_id: device,
                bound_ip_hash: None,
                ip_hint: None,
            };
            let token = create_signed_token(&priv_blob, &payload).expect("sign VT1 token");
            println!("{token}");
        }
        _ => {
            println!("ValTrack Owner Keygen Tool (NEVER distribute to end users)");
            println!("  valtrack-keygen init");
            println!("  valtrack-keygen hwid");
            println!("  valtrack-keygen mint --email user@mail.com --plan monthly --days 30 [--device HWID]");
        }
    }
}
