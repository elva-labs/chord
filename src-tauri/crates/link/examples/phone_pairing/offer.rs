//! The desktop's half alone, for a phone to pair with.

use std::io::{IsTerminal, Write};
use std::time::Duration;

use chord_link::account_api::Error as Api;
use chord_link::account_phone::desktop::{self, DesktopPairing, Status};
use chord_link::account_phone::Error;
use chord_link::account_signin::{self, Client};
use qrcode::render::unicode::Dense1x2;
use qrcode::{EcLevel, QrCode};

use crate::pairing::DESKTOP;

/// How often the pairing is read, as the desktop reads it.
const EVERY: Duration = Duration::from_secs(2);

/// Shows a code, waits for a phone to use it, asks whether to add that
/// phone and waits for it to finish.
pub fn offer(client: &Client) -> Result<(), Box<dyn std::error::Error>> {
    let mut pairing = desktop::open(client, DESKTOP)?;
    let Status::Open { code, link, .. } = pairing.status() else {
        return Err("the desktop shows no code".into());
    };
    if std::io::stdout().is_terminal() {
        print_qr(&link)?;
    }
    println!("Code to type:  {code}\nQR code link:  {link}\n\nWaiting for the phone...");

    let Status::Request {
        name,
        platform,
        chord_version,
        ..
    } = next(client, &mut pairing, |status| {
        matches!(status, Status::Open { .. })
    })?
    else {
        return Err("the code ran out before a phone used it".into());
    };
    println!("{name:?} ({platform:?}, Chord {chord_version:?}) asks to join.");
    print!("Type the six digits on the phone, or press Enter to cancel. ");
    std::io::stdout().flush()?;
    let mut typed = String::new();
    std::io::stdin().read_line(&mut typed)?;
    if typed.trim().is_empty() {
        pairing.not_me(client)?;
        println!("Not added.");
        return Ok(());
    }

    match pairing.add(client, &typed.trim().replace(' ', "")) {
        Ok(_) => {}
        // The answer is made, and reading the pairing sends it again.
        Err(error) if passing(&error) && matches!(pairing.status(), Status::Adding { .. }) => {}
        Err(error) => return Err(error.into()),
    }
    match next(client, &mut pairing, |status| {
        matches!(status, Status::Adding { .. })
    })? {
        Status::Added { phone } => {
            println!("Added as device {phone}.");
            Ok(())
        }
        _ => Err("the phone did not finish, and may hold the account key".into()),
    }
}

/// Reads the pairing until it is no longer `waiting`. A call that a later
/// one may get past is made again, and before Add only until the code's
/// time has passed.
fn next(
    client: &Client,
    pairing: &mut DesktopPairing,
    waiting: impl Fn(&Status) -> bool,
) -> Result<Status, Error> {
    loop {
        std::thread::sleep(EVERY);
        match pairing.poll(client) {
            Ok(status) if !waiting(&status) => return Ok(status),
            Ok(_) => {}
            Err(error) if passing(&error) => {
                eprintln!("{error}; trying again");
                match pairing.status() {
                    Status::Open { expires, .. } | Status::Request { expires, .. }
                        if account_signin::now() >= expires =>
                    {
                        return Ok(Status::Expired);
                    }
                    status if !waiting(&status) => return Ok(status),
                    _ => {}
                }
            }
            Err(error) => {
                let _ = pairing.not_me(client);
                return Err(error);
            }
        }
    }
}

/// Whether a later call may get past `error`.
fn passing(error: &Error) -> bool {
    matches!(
        error,
        Error::Api(
            Api::Unreachable(_) | Api::Server(_) | Api::RateLimited { .. } | Api::SessionChanged
        ) | Error::Store(_)
    )
}

/// The QR code of `link`, black on white whatever the terminal's colours.
fn print_qr(link: &str) -> Result<(), String> {
    let code = QrCode::with_error_correction_level(link, EcLevel::M)
        .map_err(|error| format!("no QR code of the link: {error}"))?;
    for line in code.render::<Dense1x2>().build().lines() {
        println!("\x1b[30;107m{line}\x1b[0m");
    }
    Ok(())
}
