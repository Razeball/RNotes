use crate::document_model::{Node, TextNode, TableRow, TableCell, ListItemNode, Alignment, ImageSize, DocumentMeta, ViewMode, EmbeddedFont, EmbeddedFace};
use std::io::{Cursor, Read, Result, Error, ErrorKind};

// Every tag, flag bit and the version live in format.rs, shared with the other half.
use crate::format::*;

/// Decodes a binary .rdocx document into a Vec<Node>
#[allow(dead_code)]
pub fn decode_document(data: &[u8]) -> Result<Vec<Node>> {
    let (nodes, _meta) = decode_document_with_meta(data)?;
    Ok(nodes)
}


#[allow(dead_code)]
pub fn decode_document_with_meta(data: &[u8]) -> Result<(Vec<Node>, DocumentMeta)> {
    let (nodes, meta, _fonts) = decode_document_with_fonts(data)?;
    Ok((nodes, meta))
}

/// The whole document, including the fonts a v5 file carries (none for older versions).
pub fn decode_document_with_fonts(data: &[u8]) -> Result<(Vec<Node>, DocumentMeta, Vec<EmbeddedFont>)> {
    let mut cursor = Cursor::new(data);
    
    // Read and verify magic bytes
    let mut magic = [0u8; 3];
    cursor.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(Error::new(ErrorKind::InvalidData, "Invalid magic bytes: not a valid .rdocx file"));
    }
    
    // Read version
    let mut version = [0u8; 1];
    cursor.read_exact(&mut version)?;
    let version = version[0];

    // Derived from the encoder's version, so raising it can never leave freshly saved files
    // unreadable. This used to be a hand-written `1..=4`.
    if !(1..=VERSION).contains(&version) {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("Unsupported version: {} (expected 1 to {})", version, VERSION)
        ));
    }

    // Read metadata if v2
    let meta = if version >= 2 {
        let mut view_mode_byte = [0u8; 1];
        cursor.read_exact(&mut view_mode_byte)?;
        let view_mode = match view_mode_byte[0] {
            1 => ViewMode::Document,
            _ => ViewMode::Notepad,
        };

        let mut meta_flags_byte = [0u8; 1];
        cursor.read_exact(&mut meta_flags_byte)?;
        let header_enabled = meta_flags_byte[0] & 1 != 0;
        let footer_enabled = meta_flags_byte[0] & 2 != 0;

        let header_len = read_u16(&mut cursor)?;
        let header_text = read_utf8_string(&mut cursor, header_len as usize)?;

        let footer_len = read_u16(&mut cursor)?;
        let footer_text = read_utf8_string(&mut cursor, footer_len as usize)?;

        DocumentMeta {
            view_mode,
            header_enabled,
            footer_enabled,
            header_text,
            footer_text,
        }
    } else {
        DocumentMeta::default()
    };
    
    let node_count = read_u32(&mut cursor)?;
    
    let mut nodes = Vec::with_capacity(node_count as usize);
    for _ in 0..node_count {
        let node = decode_node(&mut cursor, version)?;
        nodes.push(node);
    }

    let fonts = if version >= 5 { decode_fonts(&mut cursor)? } else { Vec::new() };

    Ok((nodes, meta, fonts))
}

fn decode_fonts(cursor: &mut Cursor<&[u8]>) -> Result<Vec<EmbeddedFont>> {
    let family_count = read_u16(cursor)?;
    let mut fonts = Vec::with_capacity(family_count as usize);
    for _ in 0..family_count {
        let mut name_len = [0u8; 1];
        cursor.read_exact(&mut name_len)?;
        let family = read_utf8_string(cursor, name_len[0] as usize)?;
        let mut face_count = [0u8; 1];
        cursor.read_exact(&mut face_count)?;
        let mut faces = Vec::with_capacity(face_count[0] as usize);
        for _ in 0..face_count[0] {
            let weight_min = read_u16(cursor)?;
            let weight_max = read_u16(cursor)?;
            let mut flags = [0u8; 1];
            cursor.read_exact(&mut flags)?;
            let length = read_u32(cursor)? as usize;
            // A damaged length must not turn into a multi-gigabyte allocation before read_exact fails.
            let remaining = cursor.get_ref().len().saturating_sub(cursor.position() as usize);
            if length > remaining {
                return Err(Error::new(ErrorKind::UnexpectedEof, "Embedded font is cut short"));
            }
            let mut data = vec![0u8; length];
            cursor.read_exact(&mut data)?;
            faces.push(EmbeddedFace {
                weight_min,
                weight_max,
                italic: flags[0] & (1 << FONT_FACE_ITALIC) != 0,
                data,
            });
        }
        fonts.push(EmbeddedFont { family, faces });
    }
    Ok(fonts)
}

fn decode_node(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<Node> {

    let mut node_type = [0u8; 1];
    cursor.read_exact(&mut node_type)?;
    
    match node_type[0] {
        NODE_PARAGRAPH => decode_standard_node(cursor, version, |alignment, children| {
            Node::Paragraph { alignment, children }
        }),
        NODE_HEADER => decode_standard_node(cursor, version, |alignment, children| {
            Node::Header { alignment, children }
        }),
        NODE_HEADER2 => decode_standard_node(cursor, version, |alignment, children| {
            Node::Header2 { alignment, children }
        }),
        NODE_HEADER3 => decode_standard_node(cursor, version, |alignment, children| {
            Node::Header3 { alignment, children }
        }),
        NODE_HEADER4 => decode_standard_node(cursor, version, |alignment, children| {
            Node::Header4 { alignment, children }
        }),
        NODE_ULIST => decode_list_node(cursor, version, |alignment, children| {
            Node::UList { alignment, children }
        }),
        NODE_OLIST => decode_list_node(cursor, version, |alignment, children| {
            Node::OList { alignment, children }
        }),
        NODE_LIST_ITEM => decode_standard_node(cursor, version, |alignment, children| {
            Node::ListItem { alignment, children }
        }),
        NODE_CHECK => decode_flagged_node(cursor, version, |flags, alignment, children| {
            Node::Check {
                alignment,
                checked: Some(flags & (1 << FLAG_CHECK_CHECKED) != 0),
                children,
            }
        }),
        NODE_IMAGE => decode_image_node(cursor, version),
        NODE_TABLE => decode_table_node(cursor, version),
        NODE_TABLE_ROW => decode_table_row_node(cursor, version),
        NODE_TABLE_CELL => decode_table_cell_node(cursor, version),
        _ => Err(Error::new(ErrorKind::InvalidData, format!("Unknown node type: 0x{:02X}", node_type[0]))),
    }
}

fn decode_standard_node<F>(cursor: &mut Cursor<&[u8]>, version: u8, constructor: F) -> Result<Node>
where
    F: FnOnce(Option<Alignment>, Vec<TextNode>) -> Node,
{
    decode_flagged_node(cursor, version, |_flags, alignment, children| constructor(alignment, children))
}

/// Same layout as a standard node, but hands the raw flag byte to node types that own bits in it.
fn decode_flagged_node<F>(cursor: &mut Cursor<&[u8]>, version: u8, constructor: F) -> Result<Node>
where
    F: FnOnce(u8, Option<Alignment>, Vec<TextNode>) -> Node,
{

    let mut flags = [0u8; 1];
    cursor.read_exact(&mut flags)?;
    let flags = flags[0];
    

    let alignment = if flags & (1 << FLAG_HAS_ALIGNMENT) != 0 {
        let align_value = (flags >> 4) & 0x03;
        Some(u8_to_alignment(align_value))
    } else {
        None
    };
    
    let children_count = read_u32(cursor)?;
    
    let mut children = Vec::with_capacity(children_count as usize);
    for _ in 0..children_count {
        let text_node = decode_text_node(cursor, version)?;
        children.push(text_node);
    }
    
    Ok(constructor(flags, alignment, children))
}

fn decode_list_node<F>(cursor: &mut Cursor<&[u8]>, version: u8, constructor: F) -> Result<Node>
where
    F: FnOnce(Option<Alignment>, Vec<ListItemNode>) -> Node,
{
   
    let mut flags = [0u8; 1];
    cursor.read_exact(&mut flags)?;
    let flags = flags[0];
    
   
    let alignment = if flags & (1 << FLAG_HAS_ALIGNMENT) != 0 {
        let align_value = (flags >> 4) & 0x03;
        Some(u8_to_alignment(align_value))
    } else {
        None
    };
    
    let children_count = read_u32(cursor)?;
    
    let mut children = Vec::with_capacity(children_count as usize);
    for _ in 0..children_count {
        let mut item_flags = [0u8; 1];
        cursor.read_exact(&mut item_flags)?;
        let item_flags = item_flags[0];
        
        let item_alignment = if item_flags & (1 << FLAG_HAS_ALIGNMENT) != 0 {
            let align_value = (item_flags >> 4) & 0x03;
            Some(u8_to_alignment(align_value))
        } else {
            None
        };
        
        let text_count = read_u32(cursor)?;
        
        let mut text_nodes = Vec::with_capacity(text_count as usize);
        for _ in 0..text_count {
            let text_node = decode_text_node(cursor, version)?;
            text_nodes.push(text_node);
        }
        


        children.push(ListItemNode {
            node_type: "list-item".to_string(),
            alignment: item_alignment,
            children: text_nodes,
        });
    }
    
    Ok(constructor(alignment, children))
}

fn decode_image_node(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<Node> {

    let mut flags = [0u8; 1];
    cursor.read_exact(&mut flags)?;
    let flags = flags[0];
    
    let url = if flags & (1 << FLAG_IMAGE_EMBEDDED) != 0 {

        let mut format = [0u8; 1];
        cursor.read_exact(&mut format)?;
        let format = format[0];
        
        let data_len = read_u32(cursor)?;
        
        let mut image_data = vec![0u8; data_len as usize];
        cursor.read_exact(&mut image_data)?;
        
        Some(save_embedded_image(&image_data, format)?)
    } else if flags & (1 << FLAG_HAS_URL) != 0 {
        let url_len = read_u16(cursor)?;
        let url_str = read_utf8_string(cursor, url_len as usize)?;
        Some(url_str)
    } else {
        None
    };
    
    let size = if flags & (1 << FLAG_HAS_IMAGE_SIZE) != 0 {
        let mut size_byte = [0u8; 1];
        cursor.read_exact(&mut size_byte)?;
        Some(u8_to_image_size(size_byte[0]))
    } else {
        None
    };

    let alignment = if flags & (1 << FLAG_HAS_ALIGNMENT) != 0 {
        let mut align_byte = [0u8; 1];
        cursor.read_exact(&mut align_byte)?;
        Some(u8_to_alignment(align_byte[0]))
    } else {
        None
    };

    let caption = if flags & (1 << FLAG_HAS_CAPTION) != 0 {
        let cap_len = read_u16(cursor)?;
        Some(read_utf8_string(cursor, cap_len as usize)?)
    } else {
        None
    };

    let subtitle = if flags & (1 << FLAG_HAS_SUBTITLE) != 0 {
        let sub_len = read_u16(cursor)?;
        Some(read_utf8_string(cursor, sub_len as usize)?)
    } else {
        None
    };

    let title = if flags & (1 << FLAG_HAS_TITLE) != 0 {
        let title_len = read_u16(cursor)?;
        Some(read_utf8_string(cursor, title_len as usize)?)
    } else {
        None
    };
    
    let children_count = read_u32(cursor)?;
    
    let mut children = Vec::with_capacity(children_count as usize);
    for _ in 0..children_count {
        let text_node = decode_text_node(cursor, version)?;
        children.push(text_node);
    }
    
    Ok(Node::Image { url, size, alignment, caption, subtitle, title, children })
}

/// Save an embedded image to temp directory and return the path
fn save_embedded_image(data: &[u8], format: u8) -> Result<String> {
    use uuid::Uuid;
    
    let extension = match format {
        IMAGE_FORMAT_PNG => "png",
        IMAGE_FORMAT_JPG => "jpg",
        IMAGE_FORMAT_BMP => "bmp",
        IMAGE_FORMAT_GIF => "gif",
        IMAGE_FORMAT_WEBP => "webp",
        _ => "png", 
    };
    let images_dir = std::env::temp_dir().join("rnotes_images");
    if !images_dir.exists() {
        std::fs::create_dir_all(&images_dir)
            .map_err(|e| Error::new(ErrorKind::Other, format!("Failed to create images dir: {}", e)))?;
    }
    let filename = format!("{}.{}", Uuid::new_v4(), extension);
    let filepath = images_dir.join(&filename);
    
    std::fs::write(&filepath, data)
        .map_err(|e| Error::new(ErrorKind::Other, format!("Failed to write image: {}", e)))?;
    
    Ok(filepath.to_string_lossy().to_string())
}

fn decode_table_node(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<Node> {

    let mut _flags = [0u8; 1];
    cursor.read_exact(&mut _flags)?;
    
    let row_count = read_u32(cursor)?;
    
    let mut children = Vec::with_capacity(row_count as usize);
    for _ in 0..row_count {
        let row = decode_table_row_inner(cursor, version)?;
        children.push(row);
    }
    
    Ok(Node::Table { children })
}

fn decode_table_row_node(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<Node> {

    let mut _flags = [0u8; 1];
    cursor.read_exact(&mut _flags)?;
    
    let row = decode_table_row_inner(cursor, version)?;
    Ok(Node::TableRow { children: row.children })
}

fn decode_table_row_inner(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<TableRow> {

    let cell_count = read_u32(cursor)?;

    let mut children = Vec::with_capacity(cell_count as usize);
    for _ in 0..cell_count {
        let cell = decode_table_cell_inner(cursor, version)?;
        children.push(cell);
    }
    
    Ok(TableRow {
        node_type: "table-row".to_string(),
        children,
    })
}

fn decode_table_cell_node(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<Node> {
    let mut _flags = [0u8; 1];
    cursor.read_exact(&mut _flags)?;
    
    let cell = decode_table_cell_inner(cursor, version)?;
    Ok(Node::TableCell { children: cell.children })
}

fn decode_table_cell_inner(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<TableCell> {
    let text_node_count = read_u32(cursor)?;
    
    let mut children = Vec::with_capacity(text_node_count as usize);
    for _ in 0..text_node_count {
        let text_node = decode_text_node(cursor, version)?;
        children.push(text_node);
    }
    
    Ok(TableCell {
        node_type: "table-cell".to_string(),
        children,
    })
}

fn decode_text_node(cursor: &mut Cursor<&[u8]>, version: u8) -> Result<TextNode> {

    let mut style_flags = [0u8; 1];
    cursor.read_exact(&mut style_flags)?;
    let style_flags = style_flags[0];
    
    let text_len = read_u16(cursor)?;
    
    let href_len = read_u16(cursor)?;
    let href = if href_len > 0 {
        Some(read_utf8_string(cursor, href_len as usize)?)
    } else {
        None
    };
    
    let font_size_value = read_u16(cursor)?;
    let font_size = if font_size_value > 0 {
        Some(font_size_value as u32)
    } else {
        None
    };
    
    let mut color_len = [0u8; 1];
    cursor.read_exact(&mut color_len)?;
    let color = if color_len[0] > 0 {
        Some(read_utf8_string(cursor, color_len[0] as usize)?)
    } else {
        None
    };

    let font_family = if version >= 3 {
        let mut font_family_len = [0u8; 1];
        cursor.read_exact(&mut font_family_len)?;
        if font_family_len[0] > 0 {
            Some(read_utf8_string(cursor, font_family_len[0] as usize)?)
        } else {
            None
        }
    } else {
        None
    };
    
    let text = read_utf8_string(cursor, text_len as usize)?;
    
    let bold = flag_to_option(style_flags, STYLE_BOLD);
    let italic = flag_to_option(style_flags, STYLE_ITALIC);
    let underline = flag_to_option(style_flags, STYLE_UNDERLINE);
    let code = flag_to_option(style_flags, STYLE_CODE);
    let quote = flag_to_option(style_flags, STYLE_QUOTE);
    let crossed_out = flag_to_option(style_flags, STYLE_CROSSED_OUT);
    let link = flag_to_option(style_flags, STYLE_LINK);
    
    Ok(TextNode {
        text,
        bold,
        italic,
        underline,
        code,
        quote,
        crossed_out,
        font_size,
        color,
        link,
        href,
        font_family,
    })
}

// Helper functions

fn read_u16(cursor: &mut Cursor<&[u8]>) -> Result<u16> {
    let mut buf = [0u8; 2];
    cursor.read_exact(&mut buf)?;
    Ok(u16::from_le_bytes(buf))
}

fn read_u32(cursor: &mut Cursor<&[u8]>) -> Result<u32> {
    let mut buf = [0u8; 4];
    cursor.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_utf8_string(cursor: &mut Cursor<&[u8]>, len: usize) -> Result<String> {
    let mut buf = vec![0u8; len];
    cursor.read_exact(&mut buf)?;
    String::from_utf8(buf)
        .map_err(|e| Error::new(ErrorKind::InvalidData, format!("Invalid UTF-8: {}", e)))
}

fn flag_to_option(flags: u8, bit: u8) -> Option<bool> {
    if flags & (1 << bit) != 0 {
        Some(true)
    } else {
        None
    }
}

fn u8_to_alignment(value: u8) -> Alignment {
    match value {
        0 => Alignment::Start,
        1 => Alignment::Center,
        2 => Alignment::End,
        3 => Alignment::Justify,
        _ => Alignment::Start, 
    }
}

fn u8_to_image_size(value: u8) -> ImageSize {
    match value {
        0 => ImageSize::Small,
        1 => ImageSize::Medium,
        2 => ImageSize::Large,
        3 => ImageSize::Original,
        _ => ImageSize::Original, 
    }
}

// Test using json to try decode it
#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::encode_document;

    #[test]
    fn test_roundtrip_simple_document() {
        let original = vec![
            Node::Paragraph {
                alignment: Some(Alignment::Center),
                children: vec![TextNode {
                    text: "Hello World".to_string(),
                    bold: Some(true),
                    italic: Some(true),
                    underline: None,
                    code: None,
                    quote: None,
                    crossed_out: None,
                    font_size: Some(16),
                    color: Some("#FF0000".to_string()),
                    link: None,
                    href: None,
                    font_family: None,
                }],
            },
        ];
        
        let encoded = encode_document(&original).expect("Encoding failed");
        let decoded = decode_document(&encoded).expect("Decoding failed");
        
        assert_eq!(decoded.len(), 1);
        
        if let Node::Paragraph { alignment, children } = &decoded[0] {
            assert!(matches!(alignment, Some(Alignment::Center)));
            assert_eq!(children.len(), 1);
            assert_eq!(children[0].text, "Hello World");
            assert_eq!(children[0].bold, Some(true));
            assert_eq!(children[0].italic, Some(true));
            assert_eq!(children[0].font_size, Some(16));
            assert_eq!(children[0].color, Some("#FF0000".to_string()));
        } else {
            panic!("Expected Paragraph node");
        }
    }

    #[test]
    fn test_roundtrip_image_node() {
        let original = vec![
            Node::Image {
                url: Some("https://example.com/image.png".to_string()),
                size: Some(ImageSize::Large),
                alignment: Some(Alignment::Center),
                caption: Some("Test caption".to_string()),
                subtitle: Some("Test subtitle".to_string()),
                title: Some("Test title".to_string()),
                children: vec![TextNode {
                    text: "Alt text".to_string(),
                    bold: None,
                    italic: None,
                    underline: None,
                    code: None,
                    quote: None,
                    crossed_out: None,
                    font_size: None,
                    color: None,
                    link: None,
                    href: None,
                    font_family: None,
                }],
            },
        ];
        
        let encoded = encode_document(&original).expect("Encoding failed");
        let decoded = decode_document(&encoded).expect("Decoding failed");
        
        assert_eq!(decoded.len(), 1);
        
        if let Node::Image { url, size, alignment, caption, subtitle, title, children } = &decoded[0] {
            assert_eq!(url, &Some("https://example.com/image.png".to_string()));
            assert!(matches!(size, Some(ImageSize::Large)));
            assert!(matches!(alignment, Some(Alignment::Center)));
            assert_eq!(caption, &Some("Test caption".to_string()));
            assert_eq!(subtitle, &Some("Test subtitle".to_string()));
            assert_eq!(title, &Some("Test title".to_string()));
            assert_eq!(children[0].text, "Alt text");
        } else {
            panic!("Expected Image node");
        }
    }

    #[test]
    fn test_roundtrip_table() {
        let original = vec![
            Node::Table {
                children: vec![
                    TableRow {
                        node_type: "table-row".to_string(),
                        children: vec![
                            TableCell {
                                node_type: "table-cell".to_string(),
                                children: vec![TextNode {
                                    text: "Cell 1".to_string(),
                                    bold: Some(true),
                                    italic: None,
                                    underline: None,
                                    code: None,
                                    quote: None,
                                    crossed_out: None,
                                    font_size: None,
                                    color: None,
                                    link: None,
                                    href: None,
                                    font_family: None,
                                }],
                            },
                            TableCell {
                                node_type: "table-cell".to_string(),
                                children: vec![TextNode {
                                    text: "Cell 2".to_string(),
                                    bold: None,
                                    italic: None,
                                    underline: None,
                                    code: None,
                                    quote: None,
                                    crossed_out: None,
                                    font_size: None,
                                    color: None,
                                    link: None,
                                    href: None,
                                    font_family: None,
                                }],
                            },
                        ],
                    },
                ],
            },
        ];
        
        let encoded = encode_document(&original).expect("Encoding failed");
        let decoded = decode_document(&encoded).expect("Decoding failed");
        
        assert_eq!(decoded.len(), 1);
        
        if let Node::Table { children } = &decoded[0] {
            assert_eq!(children.len(), 1);
            assert_eq!(children[0].children.len(), 2);
            assert_eq!(children[0].children[0].children[0].text, "Cell 1");
            assert_eq!(children[0].children[1].children[0].text, "Cell 2");
        } else {
            panic!("Expected Table node");
        }
    }

    #[test]
    fn test_roundtrip_check_items() {
        let item = |text: &str, checked: bool| Node::Check {
            alignment: Some(Alignment::Start),
            checked: Some(checked),
            children: vec![TextNode {
                text: text.to_string(),
                bold: None,
                italic: None,
                underline: None,
                code: None,
                quote: None,
                crossed_out: None,
                font_size: None,
                color: None,
                link: None,
                href: None,
                font_family: None,
            }],
        };

        // The checked state shares its byte with the alignment, so both have to survive together.
        let original = vec![item("done", true), item("pending", false)];

        let encoded = encode_document(&original).expect("Encoding failed");
        let decoded = decode_document(&encoded).expect("Decoding failed");

        assert_eq!(decoded.len(), 2);

        match (&decoded[0], &decoded[1]) {
            (
                Node::Check { alignment, checked, children },
                Node::Check { checked: second_checked, children: second_children, .. },
            ) => {
                assert!(matches!(alignment, Some(Alignment::Start)));
                assert_eq!(*checked, Some(true));
                assert_eq!(children[0].text, "done");
                assert_eq!(*second_checked, Some(false));
                assert_eq!(second_children[0].text, "pending");
            }
            other => panic!("Expected two Check nodes, got {:?}", other),
        }
    }

    #[test]
    fn test_invalid_magic_bytes() {
        let invalid_data = b"XXX\x01\x00\x00\x00\x00";
        let result = decode_document(invalid_data);
        assert!(result.is_err());
    }

    #[test]
    fn test_invalid_version() {
        let invalid_data = b"RDC\x99\x00\x00\x00\x00";
        let result = decode_document(invalid_data);
        assert!(result.is_err());
    }

    #[test]
    fn test_roundtrip_list() {
        use crate::document_model::ListItemNode;
        
        let original = vec![
            Node::UList {
                alignment: None,
                children: vec![
                    ListItemNode {
                        node_type: "list-item".to_string(),
                        alignment: None,
                        children: vec![TextNode {
                            text: "Item 1".to_string(),
                            bold: Some(true),
                            italic: None,
                            underline: None,
                            code: None,
                            quote: None,
                            crossed_out: None,
                            font_size: None,
                            color: None,
                            link: None,
                            href: None,
                            font_family: None,
                        }],
                    },
                    ListItemNode {
                        node_type: "list-item".to_string(),
                        alignment: None,
                        children: vec![TextNode {
                            text: "Item 2".to_string(),
                            bold: None,
                            italic: Some(true),
                            underline: None,
                            code: None,
                            quote: None,
                            crossed_out: None,
                            font_size: None,
                            color: None,
                            link: None,
                            href: None,
                            font_family: None,
                        }],
                    },
                ],
            },
        ];
        
        let encoded = encode_document(&original).expect("Encoding failed");
        let decoded = decode_document(&encoded).expect("Decoding failed");
        
        assert_eq!(decoded.len(), 1);
        
        if let Node::UList { alignment, children } = &decoded[0] {
            assert!(alignment.is_none());
            assert_eq!(children.len(), 2);
            assert_eq!(children[0].children[0].text, "Item 1");
            assert_eq!(children[0].children[0].bold, Some(true));
            assert_eq!(children[1].children[0].text, "Item 2");
            assert_eq!(children[1].children[0].italic, Some(true));
        } else {
            panic!("Expected UList node");
        }
    }

    fn one_paragraph() -> Vec<Node> {
        vec![Node::Paragraph {
            alignment: None,
            children: vec![TextNode { text: "Hola".into(), font_family: Some("Mi Fuente".into()), ..Default::default() }],
        }]
    }

    fn sample_fonts() -> Vec<EmbeddedFont> {
        vec![EmbeddedFont {
            family: "Mi Fuente".into(),
            faces: vec![
                EmbeddedFace { weight_min: 400, weight_max: 400, italic: false, data: vec![1, 2, 3, 4] },
                EmbeddedFace { weight_min: 100, weight_max: 900, italic: true, data: vec![9; 300] },
            ],
        }]
    }

    #[test]
    fn test_roundtrip_embedded_fonts() {
        use crate::encoder::encode_document_with_fonts;
        let encoded = encode_document_with_fonts(&one_paragraph(), &DocumentMeta::default(), &sample_fonts()).unwrap();
        let (nodes, _meta, fonts) = decode_document_with_fonts(&encoded).unwrap();
        assert_eq!(fonts, sample_fonts());
        assert_eq!(nodes.len(), 1);
    }

    /// Without fonts the file is a plain v4 file — no font block — so RNotes 0.6 still opens it.
    #[test]
    fn test_document_without_fonts_is_written_as_v4() {
        let bytes = encode_document(&one_paragraph()).unwrap();
        assert_eq!(bytes[3], 4);
        let (nodes, _meta, fonts) = decode_document_with_fonts(&bytes).unwrap();
        assert_eq!(nodes.len(), 1);
        assert!(fonts.is_empty());

        use crate::encoder::encode_document_with_fonts;
        let with_fonts = encode_document_with_fonts(&one_paragraph(), &DocumentMeta::default(), &sample_fonts()).unwrap();
        assert_eq!(with_fonts[3], 5);
    }

    #[test]
    fn test_damaged_font_length_is_an_error_not_an_allocation() {
        use crate::encoder::encode_document_with_fonts;
        let mut bytes = encode_document_with_fonts(&one_paragraph(), &DocumentMeta::default(), &sample_fonts()).unwrap();
        // The last face is 300 bytes; cut into it.
        bytes.truncate(bytes.len() - 10);
        assert!(decode_document_with_fonts(&bytes).is_err());
    }
}
