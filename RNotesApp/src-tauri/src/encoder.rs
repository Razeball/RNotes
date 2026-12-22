use crate::document_model::{Node, TextNode, TableRow, TableCell, ListItemNode, Alignment, ImageSize, DocumentMeta, ViewMode, EmbeddedFont};
use std::io::{Write, Result, Error, ErrorKind};

// Every tag, flag bit and the version live in format.rs, shared with the other half.
use crate::format::*;

/// Encodes a document to the binary .rdocx format
#[allow(dead_code)]
pub fn encode_document(nodes: &[Node]) -> Result<Vec<u8>> {
    encode_document_with_meta(nodes, &DocumentMeta::default())
}


pub fn encode_document_with_meta(nodes: &[Node], meta: &DocumentMeta) -> Result<Vec<u8>> {
    encode_document_with_fonts(nodes, meta, &[])
}

/// The whole document: metadata, nodes, then (v5) the fonts it carries. The font block comes last so
/// everything before it is laid out exactly as in v4.
pub fn encode_document_with_fonts(nodes: &[Node], meta: &DocumentMeta, fonts: &[EmbeddedFont]) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
      
    buffer.write_all(MAGIC)?;

    // A file without fonts is written as the version before them, so older RNotes still open it.
    let embeds_fonts = fonts.iter().any(|font| !font.faces.is_empty() && !font.family.is_empty());
    buffer.write_all(&[if embeds_fonts { VERSION } else { VERSION_WITHOUT_FONTS }])?;


    let view_mode_byte: u8 = match meta.view_mode {
        ViewMode::Notepad => 0,
        ViewMode::Document => 1,
    };
    buffer.write_all(&[view_mode_byte])?;

    let mut meta_flags: u8 = 0;
    if meta.header_enabled { meta_flags |= 1; }
    if meta.footer_enabled { meta_flags |= 2; }
    buffer.write_all(&[meta_flags])?;


    let header_bytes = meta.header_text.as_bytes();
    buffer.write_all(&(header_bytes.len() as u16).to_le_bytes())?;
    buffer.write_all(header_bytes)?;

    let footer_bytes = meta.footer_text.as_bytes();
    buffer.write_all(&(footer_bytes.len() as u16).to_le_bytes())?;
    buffer.write_all(footer_bytes)?;
    
    // Write node count (u32 little-endian)
    let node_count = nodes.len() as u32;
    buffer.write_all(&node_count.to_le_bytes())?;
    
    for node in nodes {
        encode_node(&mut buffer, node)?;
    }

    if embeds_fonts {
        encode_fonts(&mut buffer, fonts)?;
    }

    Ok(buffer)
}

/// `u16` family count, then per family a `u8`-prefixed name and a `u8` face count, then per face its
/// weight range (`u16` each), a flag byte and the file's bytes behind a `u32` length.
fn encode_fonts(buffer: &mut Vec<u8>, fonts: &[EmbeddedFont]) -> Result<()> {
    let fonts: Vec<&EmbeddedFont> = fonts
        .iter()
        .filter(|font| !font.faces.is_empty() && !font.family.is_empty())
        .collect();
    if fonts.len() > u16::MAX as usize {
        return Err(Error::new(ErrorKind::InvalidInput, "Too many embedded fonts"));
    }
    buffer.write_all(&(fonts.len() as u16).to_le_bytes())?;
    for font in fonts {
        let name = font.family.as_bytes();
        if name.len() > u8::MAX as usize || font.faces.len() > u8::MAX as usize {
            return Err(Error::new(ErrorKind::InvalidInput, format!("Font family too large to embed: {}", font.family)));
        }
        buffer.write_all(&[name.len() as u8])?;
        buffer.write_all(name)?;
        buffer.write_all(&[font.faces.len() as u8])?;
        for face in &font.faces {
            let length = u32::try_from(face.data.len())
                .map_err(|_| Error::new(ErrorKind::InvalidInput, format!("Font file too large to embed: {}", font.family)))?;
            buffer.write_all(&face.weight_min.to_le_bytes())?;
            buffer.write_all(&face.weight_max.to_le_bytes())?;
            buffer.write_all(&[(face.italic as u8) << FONT_FACE_ITALIC])?;
            buffer.write_all(&length.to_le_bytes())?;
            buffer.write_all(&face.data)?;
        }
    }
    Ok(())
}

// Encode base on each node 
fn encode_node(buffer: &mut Vec<u8>, node: &Node) -> Result<()> {
    match node {
        Node::Paragraph { alignment, children } => {
            encode_standard_node(buffer, NODE_PARAGRAPH, alignment, children)?;
        }
        Node::Header { alignment, children } => {
            encode_standard_node(buffer, NODE_HEADER, alignment, children)?;
        }
        Node::Header2 { alignment, children } => {
            encode_standard_node(buffer, NODE_HEADER2, alignment, children)?;
        }
        Node::Header3 { alignment, children } => {
            encode_standard_node(buffer, NODE_HEADER3, alignment, children)?;
        }
        Node::Header4 { alignment, children } => {
            encode_standard_node(buffer, NODE_HEADER4, alignment, children)?;
        }
        Node::UList { alignment, children } => {
            encode_list_node(buffer, NODE_ULIST, alignment, children)?;
        }
        Node::OList { alignment, children } => {
            encode_list_node(buffer, NODE_OLIST, alignment, children)?;
        }
        Node::ListItem { alignment, children } => {
            encode_standard_node(buffer, NODE_LIST_ITEM, alignment, children)?;
        }
        Node::Check { alignment, checked, children } => {
            let extra = if checked.unwrap_or(false) { 1 << FLAG_CHECK_CHECKED } else { 0 };
            encode_flagged_node(buffer, NODE_CHECK, alignment, extra, children)?;
        }
        Node::Image { url, size, alignment, caption, subtitle, title, children } => {
            encode_image_node(buffer, url, size, alignment, caption, subtitle, title, children)?;
        }
        Node::Table { children } => {
            encode_table_node(buffer, children)?;
        }
        Node::TableRow { children } => {
            encode_table_row(buffer, children)?;
        }
        Node::TableCell { children } => {
            encode_table_cell(buffer, children)?;
        }
    }
    
    Ok(())
}

fn encode_standard_node(
    buffer: &mut Vec<u8>,
    node_type: u8,
    alignment: &Option<Alignment>,
    children: &[TextNode],
) -> Result<()> {
    encode_flagged_node(buffer, node_type, alignment, 0, children)
}

/// Same layout as a standard node, with room for flag bits the node type owns on its own.
fn encode_flagged_node(
    buffer: &mut Vec<u8>,
    node_type: u8,
    alignment: &Option<Alignment>,
    extra_flags: u8,
    children: &[TextNode],
) -> Result<()> {

    buffer.write_all(&[node_type])?;
    

    let mut flags: u8 = extra_flags;
    if let Some(align) = alignment {
        flags |= 1 << FLAG_HAS_ALIGNMENT;
        flags |= (alignment_to_u8(align) & 0x03) << 4;
    }
    buffer.write_all(&[flags])?;
    
    let children_count = children.len() as u32;
    buffer.write_all(&children_count.to_le_bytes())?;
    
    for text_node in children {
        encode_text_node(buffer, text_node)?;
    }
    
    Ok(())
}

fn encode_list_node(
    buffer: &mut Vec<u8>,
    node_type: u8,
    alignment: &Option<Alignment>,
    children: &[ListItemNode],
) -> Result<()> {
  
    buffer.write_all(&[node_type])?;
    
   
    let mut flags: u8 = 0;
    if let Some(align) = alignment {
        flags |= 1 << FLAG_HAS_ALIGNMENT;
        flags |= (alignment_to_u8(align) & 0x03) << 4;
    }
    buffer.write_all(&[flags])?;
    
    
    let children_count = children.len() as u32;
    buffer.write_all(&children_count.to_le_bytes())?;
    
    
    for list_item in children {
      
        let mut item_flags: u8 = 0;
        if let Some(align) = &list_item.alignment {
            item_flags |= 1 << FLAG_HAS_ALIGNMENT;
            item_flags |= (alignment_to_u8(align) & 0x03) << 4;
        }
        buffer.write_all(&[item_flags])?;
        
        
        let text_count = list_item.children.len() as u32;
        buffer.write_all(&text_count.to_le_bytes())?;
        
        
        for text_node in &list_item.children {
            encode_text_node(buffer, text_node)?;
        }
    }
    
    Ok(())
}

fn encode_image_node(
    buffer: &mut Vec<u8>,
    url: &Option<String>,
    size: &Option<ImageSize>,
    alignment: &Option<Alignment>,
    caption: &Option<String>,
    subtitle: &Option<String>,
    title: &Option<String>,
    children: &[TextNode],
) -> Result<()> {
    buffer.write_all(&[NODE_IMAGE])?;
    
    // Check if it is possible to embed the image
    let embedded_image = url.as_ref().and_then(|url_str| {
        try_read_local_image(url_str)
    });
    
    let mut flags: u8 = 0;
    if embedded_image.is_some() {
        flags |= 1 << FLAG_IMAGE_EMBEDDED;
    } else if url.is_some() {
        flags |= 1 << FLAG_HAS_URL;
    }
    if size.is_some() {
        flags |= 1 << FLAG_HAS_IMAGE_SIZE;
    }
    if alignment.is_some() {
        flags |= 1 << FLAG_HAS_ALIGNMENT;
    }
    if caption.is_some() {
        flags |= 1 << FLAG_HAS_CAPTION;
    }
    if subtitle.is_some() {
        flags |= 1 << FLAG_HAS_SUBTITLE;
    }
    if title.is_some() {
        flags |= 1 << FLAG_HAS_TITLE;
    }
    buffer.write_all(&[flags])?;
    

    if let Some((format, image_data)) = embedded_image {

        buffer.write_all(&[format])?;

        let data_len = image_data.len() as u32;
        buffer.write_all(&data_len.to_le_bytes())?;

        buffer.write_all(&image_data)?;
    } else if let Some(url_str) = url {
        let url_bytes = url_str.as_bytes();
        let url_len = url_bytes.len() as u16;
        buffer.write_all(&url_len.to_le_bytes())?;
        buffer.write_all(url_bytes)?;
    }
    
    // Write image size if present
    if let Some(img_size) = size {
        buffer.write_all(&[image_size_to_u8(img_size)])?;
    }

    // Write alignment if present
    if let Some(align) = alignment {
        buffer.write_all(&[alignment_to_u8(align)])?;
    }

    // Write caption if present
    if let Some(cap) = caption {
        let cap_bytes = cap.as_bytes();
        let cap_len = cap_bytes.len() as u16;
        buffer.write_all(&cap_len.to_le_bytes())?;
        buffer.write_all(cap_bytes)?;
    }

    // Write subtitle if present
    if let Some(sub) = subtitle {
        let sub_bytes = sub.as_bytes();
        let sub_len = sub_bytes.len() as u16;
        buffer.write_all(&sub_len.to_le_bytes())?;
        buffer.write_all(sub_bytes)?;
    }

    // Write title if present
    if let Some(t) = title {
        let t_bytes = t.as_bytes();
        let t_len = t_bytes.len() as u16;
        buffer.write_all(&t_len.to_le_bytes())?;
        buffer.write_all(t_bytes)?;
    }
    
    let children_count = children.len() as u32;
    buffer.write_all(&children_count.to_le_bytes())?;
    
    for text_node in children {
        encode_text_node(buffer, text_node)?;
    }
    
    Ok(())
}

/// Recovers the filesystem path from a URL produced by the frontend's `convertFileSrc`.
fn img_url_to_path(url: &str) -> Option<String> {
    let encoded = url
        .strip_prefix("http://asset.localhost/")
        .or_else(|| url.strip_prefix("https://asset.localhost/"))
        .or_else(|| url.strip_prefix("asset://localhost/"))
        .or_else(|| url.strip_prefix("asset://"))?;

    percent_encoding::percent_decode_str(encoded)
        .decode_utf8()
        .ok()
        .map(|decoded| decoded.into_owned())
}

/// Tries to read a local image file and convert it to a suitable format for embedding
fn try_read_local_image(url: &str) -> Option<(u8, Vec<u8>)> {
    use std::path::Path;

    let recovered_img = img_url_to_path(url);
    let candidate = recovered_img.as_deref().unwrap_or(url);

    if recovered_img.is_none()
        && (candidate.starts_with("http://")
            || candidate.starts_with("https://")
            || candidate.starts_with("data:"))
    {
        return None;
    }

    let path = Path::new(candidate);

    let image_data = std::fs::read(path).ok()?;
    
    let extension = path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase());
    
    let format = match extension.as_deref() {
        Some("png") => IMAGE_FORMAT_PNG,
        Some("jpg") | Some("jpeg") => IMAGE_FORMAT_JPG,
        Some("bmp") => IMAGE_FORMAT_BMP,
        Some("gif") => IMAGE_FORMAT_GIF,
        Some("webp") => IMAGE_FORMAT_WEBP,
        _ => {
            if let Some(detected_format) = detect_image_format(&image_data) {
                detected_format
            } else {
                return convert_to_png(&image_data);
            }
        }
    };
    
    Some((format, image_data))
}

fn detect_image_format(data: &[u8]) -> Option<u8> {
    if data.len() < 4 {
        return None;
    }
    
    // PNG: 89 50 4E 47
    if data.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        return Some(IMAGE_FORMAT_PNG);
    }
    // JPEG: FF D8 FF
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(IMAGE_FORMAT_JPG);
    }
    // BMP: 42 4D
    if data.starts_with(&[0x42, 0x4D]) {
        return Some(IMAGE_FORMAT_BMP);
    }
    // GIF: 47 49 46 38
    if data.starts_with(&[0x47, 0x49, 0x46, 0x38]) {
        return Some(IMAGE_FORMAT_GIF);
    }
    // WEBP: 52 49 46 46 ... 57 45 42 50
    if data.len() >= 12 && data.starts_with(&[0x52, 0x49, 0x46, 0x46]) && &data[8..12] == b"WEBP" {
        return Some(IMAGE_FORMAT_WEBP);
    }
    
    None
}

/// Convert unknown image format to PNG as fallback
fn convert_to_png(data: &[u8]) -> Option<(u8, Vec<u8>)> {
    use std::io::Cursor;
    use image::ImageFormat;
    
    let img = image::load_from_memory(data).ok()?;
    
    let mut buffer = Cursor::new(Vec::new());
    img.write_to(&mut buffer, ImageFormat::Png).ok()?;
    
    Some((IMAGE_FORMAT_PNG, buffer.into_inner()))
}

fn encode_table_node(buffer: &mut Vec<u8>, rows: &[TableRow]) -> Result<()> {

    buffer.write_all(&[NODE_TABLE])?;
    
    buffer.write_all(&[0u8])?;
    
    let row_count = rows.len() as u32;
    buffer.write_all(&row_count.to_le_bytes())?;
    
    for row in rows {
        encode_table_row_inner(buffer, &row.children)?;
    }
    
    Ok(())
}

fn encode_table_row(buffer: &mut Vec<u8>, cells: &[TableCell]) -> Result<()> {

    buffer.write_all(&[NODE_TABLE_ROW])?;
    
    buffer.write_all(&[0u8])?;
    
    encode_table_row_inner(buffer, cells)
}

fn encode_table_row_inner(buffer: &mut Vec<u8>, cells: &[TableCell]) -> Result<()> {
    let cell_count = cells.len() as u32;
    buffer.write_all(&cell_count.to_le_bytes())?;
    
    for cell in cells {
        encode_table_cell_inner(buffer, &cell.children)?;
    }
    
    Ok(())
}

fn encode_table_cell(buffer: &mut Vec<u8>, children: &[TextNode]) -> Result<()> {

    buffer.write_all(&[NODE_TABLE_CELL])?;
    
    buffer.write_all(&[0u8])?;
    
    encode_table_cell_inner(buffer, children)
}

fn encode_table_cell_inner(buffer: &mut Vec<u8>, children: &[TextNode]) -> Result<()> {

    let text_node_count = children.len() as u32;
    buffer.write_all(&text_node_count.to_le_bytes())?;
    
    for text_node in children {
        encode_text_node(buffer, text_node)?;
    }
    
    Ok(())
}

fn encode_text_node(buffer: &mut Vec<u8>, text_node: &TextNode) -> Result<()> {

    let mut style_flags: u8 = 0;
    if text_node.bold.unwrap_or(false) {
        style_flags |= 1 << STYLE_BOLD;
    }
    if text_node.italic.unwrap_or(false) {
        style_flags |= 1 << STYLE_ITALIC;
    }
    if text_node.underline.unwrap_or(false) {
        style_flags |= 1 << STYLE_UNDERLINE;
    }
    if text_node.code.unwrap_or(false) {
        style_flags |= 1 << STYLE_CODE;
    }
    if text_node.quote.unwrap_or(false) {
        style_flags |= 1 << STYLE_QUOTE;
    }
    if text_node.crossed_out.unwrap_or(false) {
        style_flags |= 1 << STYLE_CROSSED_OUT;
    }
    if text_node.link.unwrap_or(false) {
        style_flags |= 1 << STYLE_LINK;
    }
    buffer.write_all(&[style_flags])?;
    
    let text_bytes = text_node.text.as_bytes();
    let text_len = text_bytes.len();
    if text_len > u16::MAX as usize {
        return Err(Error::new(ErrorKind::InvalidData, "Text too long for u16 length"));
    }
    buffer.write_all(&(text_len as u16).to_le_bytes())?;
    
    let href_bytes = text_node.href.as_ref().map(|s| s.as_bytes()).unwrap_or(&[]);
    let href_len = href_bytes.len();
    if href_len > u16::MAX as usize {
        return Err(Error::new(ErrorKind::InvalidData, "Href too long for u16 length"));
    }
    buffer.write_all(&(href_len as u16).to_le_bytes())?;
    buffer.write_all(href_bytes)?;
    
    let font_size = text_node.font_size.unwrap_or(0) as u16;
    buffer.write_all(&font_size.to_le_bytes())?;
    

    let color_bytes = text_node.color.as_ref().map(|s| s.as_bytes()).unwrap_or(&[]);
    let color_len = color_bytes.len();
    if color_len > u8::MAX as usize {
        return Err(Error::new(ErrorKind::InvalidData, "Color string too long for u8 length"));
    }
    buffer.write_all(&[color_len as u8])?;
    buffer.write_all(color_bytes)?;
    
    let font_family_bytes = text_node.font_family.as_ref().map(|s| s.as_bytes()).unwrap_or(&[]);
    let font_family_len = font_family_bytes.len();
    if font_family_len > u8::MAX as usize {
        return Err(Error::new(ErrorKind::InvalidData, "Font family string too long for u8 length"));
    }
    buffer.write_all(&[font_family_len as u8])?;
    buffer.write_all(font_family_bytes)?;

    buffer.write_all(text_bytes)?;
    
    Ok(())
}

fn alignment_to_u8(alignment: &Alignment) -> u8 {
    match alignment {
        Alignment::Start => 0,
        Alignment::Center => 1,
        Alignment::End => 2,
        Alignment::Justify => 3,
    }
}

fn image_size_to_u8(size: &ImageSize) -> u8 {
    match size {
        ImageSize::Small => 0,
        ImageSize::Medium => 1,
        ImageSize::Large => 2,
        ImageSize::Original => 3,
    }
}

//Test to check if the encoding works 
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_simple_document() {
        let doc = vec![
            Node::Paragraph {
                alignment: Some(Alignment::Center),
                children: vec![TextNode {
                    text: "Hello".to_string(),
                    bold: Some(true),
                    italic: None,
                    underline: None,
                    code: None,
                    quote: None,
                    crossed_out: None,
                    font_size: Some(16),
                    color: None,
                    link: None,
                    href: None,
                    font_family: None,
                }],
            },
        ];
        
        let result = encode_document(&doc);
        assert!(result.is_ok());
        
        let bytes = result.unwrap();
        // Check magic bytes
        assert_eq!(&bytes[0..3], b"RDC");
        // Check version: no embedded fonts, so the version before them.
        assert_eq!(bytes[3], VERSION_WITHOUT_FONTS);
        // Node count sits after the v2 metadata block: view mode, flags, then the
        // length-prefixed header and footer strings.
        let node_count_at = 3 + 1 + 1 + 1 + 2 + 0 + 2 + 0;
        assert_eq!(&bytes[node_count_at..node_count_at + 4], &1u32.to_le_bytes());
    }

    #[test]
    fn recovers_paths_from_asset_urls() {
        assert_eq!(
            img_url_to_path("http://asset.localhost/C%3A%5Cusers%5Cme%5Cpic%20one.png").as_deref(),
            Some(r"C:\users\me\pic one.png")
        );
        assert_eq!(
            img_url_to_path("asset://localhost/home/me/pic.png").as_deref(),
            Some("home/me/pic.png")
        );
        assert_eq!(img_url_to_path("https://example.com/pic.png"), None);
    }

    #[test]
    fn embeds_local_images_and_skips_remote_ones() {
        // 1x1 transparent PNG.
        let png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];

        let path = std::env::temp_dir().join(format!("rnotes_test_{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&path, png).expect("write temp png");
        let path_str = path.to_string_lossy().to_string();

        
        let embedded = try_read_local_image(&path_str);
        assert!(embedded.is_some(), "raw filesystem path should embed");
        assert_eq!(embedded.unwrap().0, IMAGE_FORMAT_PNG);

        let encoded: String = percent_encoding::utf8_percent_encode(
            &path_str,
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();
        let legacy = try_read_local_image(&format!("http://asset.localhost/{}", encoded));
        assert!(legacy.is_some(), "asset URL should be recovered and embedded");

        assert!(try_read_local_image("https://example.com/pic.png").is_none());

        let _ = std::fs::remove_file(&path);
    }
}
