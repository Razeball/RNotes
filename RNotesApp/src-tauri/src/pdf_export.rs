//! PDF export and printing. Both render the page the webview is showing — the frontend has already
//! switched it to the print layout — through the platform's own print engine: WebView2's
//! `PrintToPdf` on Windows, WebKitGTK's print operation on Linux.

use tauri::{command, AppHandle};
use rfd::FileDialog;
use crate::file_handler::SaveOutcome;

#[cfg(windows)]
fn webview_print_to_pdf(
    app: &AppHandle,
    path: &str,
    page_width: f64,
    page_height: f64,
    margin_top: f64,
    margin_bottom: f64,
    margin_left: f64,
    margin_right: f64,
) -> Result<(), String> {
    use std::sync::mpsc;
    use tauri::Manager;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_7, ICoreWebView2Environment6,
    };
    use webview2_com::PrintToPdfCompletedHandler;
    use windows_core::{Interface, PCWSTR};

    let (tx, rx) = mpsc::channel::<Result<(), String>>();

    let path_owned = path.to_string();

    let window = app
        .get_webview_window("main")
        .ok_or("Main window not found")?;

    window
        .with_webview(move |webview| {
            let controller = webview.controller();
            let env = webview.environment();
            unsafe {
                let core = controller
                    .CoreWebView2()
                    .expect("Failed to get CoreWebView2");
                let core7: ICoreWebView2_7 =
                    core.cast().expect("Failed to cast to ICoreWebView2_7");

                
                let env6: ICoreWebView2Environment6 =
                    env.cast().expect("Failed to cast to ICoreWebView2Environment6");
                let settings = env6
                    .CreatePrintSettings()
                    .expect("Failed to create print settings");

                let _ = settings.SetPageWidth(page_width);
                let _ = settings.SetPageHeight(page_height);
                let _ = settings.SetMarginTop(margin_top);
                let _ = settings.SetMarginBottom(margin_bottom);
                let _ = settings.SetMarginLeft(margin_left);
                let _ = settings.SetMarginRight(margin_right);
                let _ = settings.SetShouldPrintHeaderAndFooter(false);
                let _ = settings.SetShouldPrintBackgrounds(true);

                let path_wide: Vec<u16> =
                    path_owned.encode_utf16().chain(Some(0)).collect();

                let tx_clone = tx.clone();
                let handler =
                    PrintToPdfCompletedHandler::create(Box::new(move |result, success| {
                        if success && result.is_ok() {
                            let _ = tx_clone.send(Ok(()));
                        } else {
                            let _ = tx_clone.send(Err(format!(
                                "PrintToPdf failed: {:?}",
                                result
                            )));
                        }
                        Ok(())
                    }));

                if let Err(e) = core7.PrintToPdf(
                    PCWSTR(path_wide.as_ptr()),
                    &settings,
                    &handler,
                ) {
                    let _ = tx.send(Err(format!("PrintToPdf call failed: {:?}", e)));
                }
            }
        })
        .map_err(|e| e.to_string())?;

    rx.recv()
        .map_err(|_| "PDF export channel closed unexpectedly".to_string())?
}


#[command]
pub async fn export_to_pdf(
    app: AppHandle,
    page_width: f64,
    page_height: f64,
    margin_top: f64,
    margin_bottom: f64,
    margin_left: f64,
    margin_right: f64,
    document_name: Option<String>,
) -> Result<SaveOutcome, String> {
    let file_name = document_name
        .filter(|n| !n.is_empty())
        .map(|n| format!("{}.pdf", n))
        .unwrap_or_else(|| "document.pdf".to_string());

    let path = FileDialog::new()
        .set_title("Export as PDF")
        .set_directory(".")
        .set_file_name(&file_name)
        .add_filter("PDF Document", &["pdf"])
        .save_file();
    let Some(path) = path else {
        return Ok(SaveOutcome::Cancelled);
    };

    let path_str = path
        .to_str()
        .ok_or("Invalid file path")?
        .to_string();

    #[cfg(windows)]
    webview_print_to_pdf(&app, &path_str, page_width, page_height, margin_top, margin_bottom, margin_left, margin_right)?;

    #[cfg(target_os = "linux")]
    linux::print(
        &app,
        linux::Target::File(path_str.clone()),
        linux::Page { width: page_width, height: page_height, top: margin_top, bottom: margin_bottom, left: margin_left, right: margin_right },
    )?;

    #[cfg(not(any(windows, target_os = "linux")))]
    return Err("PDF export is not supported on this platform".to_string());

    Ok(SaveOutcome::Saved { path: path_str })
}


#[command]
pub async fn print_pdf(
    app: AppHandle,
    page_width: f64,
    page_height: f64,
    margin_top: f64,
    margin_bottom: f64,
    margin_left: f64,
    margin_right: f64,
) -> Result<(), String> {
    // Linux prints through the system's own dialog — choosing a printer is what a user there
    // expects — rather than a PDF handed to a viewer. Cancelling it is not an error.
    #[cfg(target_os = "linux")]
    return linux::print(
        &app,
        linux::Target::Dialog,
        linux::Page { width: page_width, height: page_height, top: margin_top, bottom: margin_bottom, left: margin_left, right: margin_right },
    )
    .map(|_printed| ());

    #[cfg(not(target_os = "linux"))]
    print_through_viewer(app, page_width, page_height, margin_top, margin_bottom, margin_left, margin_right).await
}

/// Windows prints by writing a temporary PDF and opening it in the default viewer, which owns the
/// printer dialog from there.
#[cfg(not(target_os = "linux"))]
async fn print_through_viewer(
    app: AppHandle,
    page_width: f64,
    page_height: f64,
    margin_top: f64,
    margin_bottom: f64,
    margin_left: f64,
    margin_right: f64,
) -> Result<(), String> {
    let temp_dir = std::env::temp_dir();
    let temp_path = temp_dir.join(format!("rnotes_print_{}.pdf", uuid::Uuid::new_v4()));
    let temp_path_str = temp_path
        .to_str()
        .ok_or("Invalid temp path")?
        .to_string();

    #[cfg(windows)]
    webview_print_to_pdf(&app, &temp_path_str, page_width, page_height, margin_top, margin_bottom, margin_left, margin_right)?;

    #[cfg(not(windows))]
    return Err("Printing is not supported on this platform".to_string());

    #[cfg(windows)]
    open_and_cleanup(app, temp_path).await
}

#[cfg(windows)]
async fn open_and_cleanup(app: AppHandle, path: std::path::PathBuf) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let path_str = path
        .to_str()
        .ok_or("Invalid path")?
        .to_string();

    app.opener()
        .open_path(&path_str, None::<&str>)
        .map_err(|e| format!("Failed to open PDF: {}", e))?;

    
    let cleanup_path = path.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(30));
        let _ = std::fs::remove_file(&cleanup_path);
    });

    Ok(())
}


/// WebKitGTK's print operation, the Linux counterpart of WebView2's `PrintToPdf`. It needs the GTK
/// main thread, which `with_webview` runs it on; the command waits on a channel for the outcome.
#[cfg(target_os = "linux")]
mod linux {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;

    use gtk::prelude::*;
    use tauri::{AppHandle, Manager};
    use webkit2gtk::{PrintOperation, PrintOperationExt, PrintOperationResponse};

    pub enum Target {
        /// Straight to a PDF at this path, with no dialog: GTK's "Print to File" printer.
        File(String),
        /// The system print dialog, for a real printer.
        Dialog,
    }

    /// The sheet and its margins, in inches — the same numbers WebView2 takes.
    pub struct Page {
        pub width: f64,
        pub height: f64,
        pub top: f64,
        pub bottom: f64,
        pub left: f64,
        pub right: f64,
    }

    /// `Ok(true)` when the document was printed or written, `Ok(false)` when the dialog was cancelled.
    pub fn print(app: &AppHandle, target: Target, page: Page) -> Result<bool, String> {
        let (tx, rx) = mpsc::channel::<Result<bool, String>>();
        let window = app.get_webview_window("main").ok_or("Main window not found")?;

        window
            .with_webview(move |webview| {
                let view = webview.inner();
                let operation = PrintOperation::new(&view);

                let paper = gtk::PaperSize::new_custom("rnotes-page", "RNotes", page.width, page.height, gtk::Unit::Inch);
                let setup = gtk::PageSetup::new();
                setup.set_paper_size(&paper);
                setup.set_top_margin(page.top, gtk::Unit::Inch);
                setup.set_bottom_margin(page.bottom, gtk::Unit::Inch);
                setup.set_left_margin(page.left, gtk::Unit::Inch);
                setup.set_right_margin(page.right, gtk::Unit::Inch);
                operation.set_page_setup(&setup);

                let settings = gtk::PrintSettings::new();
                settings.set_paper_size(&paper);

                // The operation runs after this closure returns, so something has to own it until it
                // reports back; the signal handlers do, and let go when it ends.
                let alive = Rc::new(RefCell::new(Some(operation.clone())));
                {
                    let (alive, tx) = (alive.clone(), tx.clone());
                    operation.connect_finished(move |_| {
                        let _ = tx.send(Ok(true));
                        alive.borrow_mut().take();
                    });
                }
                {
                    let (alive, tx) = (alive.clone(), tx.clone());
                    operation.connect_failed(move |_, error| {
                        let _ = tx.send(Err(format!("Printing failed: {error}")));
                        alive.borrow_mut().take();
                    });
                }

                match target {
                    Target::File(path) => {
                        let uri = match gtk::glib::filename_to_uri(&path, None) {
                            Ok(uri) => uri,
                            Err(error) => {
                                let _ = tx.send(Err(format!("Invalid PDF path: {error}")));
                                alive.borrow_mut().take();
                                return;
                            }
                        };
                        // The file printer is named in the user's language ("Imprimir a un archivo"),
                        // and WebKit looks the printer up by that name; GTK's own catalogue gives the
                        // exact string its file backend registered.
                        let file_printer = gtk::glib::dgettext(Some("gtk30"), "Print to File");
                        settings.set_printer(file_printer.as_str());
                        settings.set("output-uri", Some(uri.as_str()));
                        settings.set("output-file-format", Some("pdf"));
                        operation.set_print_settings(&settings);
                        operation.print();
                    }
                    Target::Dialog => {
                        operation.set_print_settings(&settings);
                        let parent = view.toplevel().and_then(|widget| widget.downcast::<gtk::Window>().ok());
                        if operation.run_dialog(parent.as_ref()) == PrintOperationResponse::Cancel {
                            let _ = tx.send(Ok(false));
                            alive.borrow_mut().take();
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        rx.recv().map_err(|_| "Printing ended without an answer".to_string())?
    }
}
