use eframe::egui;

pub(crate) struct Page {
    pub image: egui::ColorImage,
    pub count: u32,
}

#[cfg(target_os = "windows")]
pub(crate) fn render(bytes: &[u8], index: u32) -> Result<Page, String> {
    use windows::{
        Data::Pdf::{PdfDocument, PdfPageRenderOptions},
        Graphics::Imaging::BitmapEncoder,
        Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream},
        Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    };
    if !bytes.starts_with(b"%PDF-") || bytes.len() > 32 * 1024 * 1024 {
        return Err("Not a supported managed PDF".into());
    }
    let execute = || -> windows::core::Result<(Vec<u8>, u32)> {
        // The caller uses a dedicated worker, not the UI apartment.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe {
                    RoUninitialize();
                }
            }
        }
        let _apartment = Apartment;
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.join()?;
        writer.FlushAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let doc = PdfDocument::LoadFromStreamAsync(&stream)?.join()?;
        let count = doc.PageCount()?;
        if index >= count {
            return Err(windows::core::Error::new(
                windows::core::HRESULT(0x80070057_u32 as i32),
                "Page index out of range",
            ));
        }
        let page = doc.GetPage(index)?;
        let size = page.Size()?;
        if !size.Width.is_finite()
            || !size.Height.is_finite()
            || size.Width <= 0.0
            || size.Height <= 0.0
        {
            return Err(windows::core::Error::new(
                windows::core::HRESULT(0x80070057_u32 as i32),
                "Invalid PDF dimensions",
            ));
        }
        let scale = 1600.0_f32 / size.Width.max(size.Height);
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth((size.Width * scale).round().clamp(1.0, 1600.0) as u32)?;
        options.SetDestinationHeight((size.Height * scale).round().clamp(1.0, 1600.0) as u32)?;
        options.SetBitmapEncoderId(BitmapEncoder::PngEncoderId()?)?;
        let output = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&output, &options)?
            .join()?;
        let n = output.Size()?;
        if n == 0 || n > 16 * 1024 * 1024 {
            return Err(windows::core::Error::new(
                windows::core::HRESULT(0x80070057_u32 as i32),
                "Rendered PDF page exceeds the preview budget",
            ));
        }
        let reader = DataReader::CreateDataReader(&output.GetInputStreamAt(0)?)?;
        if reader.LoadAsync(n as u32)?.join()? != n as u32 {
            return Err(windows::core::Error::new(
                windows::core::HRESULT(0x80070057_u32 as i32),
                "Incomplete rendered page",
            ));
        }
        let mut png = vec![0; n as usize];
        reader.ReadBytes(&mut png)?;
        Ok((png, count))
    };
    let (png, count) = execute().map_err(|e| e.to_string())?;
    let image = super::media_library::decode_png(&png)?;
    Ok(Page { image, count })
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn render(_bytes: &[u8], _index: u32) -> Result<Page, String> {
    Err("Native PDF preview is currently available only on Windows. Extract the verified original to inspect it.".into())
}

#[cfg(all(test, target_os = "windows"))]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn pdf() -> Vec<u8> {
        let red = "1 0 0 rg\n10 10 180 180 re f\n";
        let blue = "0 0 1 rg\n10 10 180 180 re f\n";
        let objects=[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R /Resources << >> >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 6 0 R /Resources << >> >>".into(),
            format!("<< /Length {} >>\nstream\n{}endstream",red.len(),red),
            format!("<< /Length {} >>\nstream\n{}endstream",blue.len(),blue),
        ];
        let mut data = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0usize];
        for (i, object) in objects.iter().enumerate() {
            offsets.push(data.len());
            data.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, object).as_bytes());
        }
        let start = data.len();
        data.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes(),
        );
        for offset in offsets.iter().skip(1) {
            data.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        data.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        data
    }
    #[test]
    fn renders_distinct_pages_from_native_windows_pdf_engine() {
        let bytes = pdf();
        let a = render(&bytes, 0).unwrap();
        let b = render(&bytes, 1).unwrap();
        assert_eq!(a.count, 2);
        assert_eq!(b.count, 2);
        assert!(a.image.size[0] > 0 && a.image.size[1] > 0);
        assert_ne!(a.image.pixels, b.image.pixels);
        assert!(render(&bytes, 2).is_err());
        assert!(render(b"not a PDF", 0).is_err());
    }
}
