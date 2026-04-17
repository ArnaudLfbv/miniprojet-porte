use embassy_stm32::flash::{self, Flash};
use embassy_sync::{mutex::Mutex, blocking_mutex::raw::ThreadModeRawMutex};
use defmt::*;

// Flash memory configuration
pub const FLASH_START: u32 = 0x0001_0000; // Start of the flash sector to use
pub const FLASH_END: u32 = 0x0002_0000;   // End of the flash sector to use
pub const COM_SIZE: u32 = 16; // 4 bytes for signature + 1 byte for door state + 3 bytes for time (hour, minute, second) + 8 bytes padding

// Flash memory global variables
pub static G_FLASH: Mutex<ThreadModeRawMutex, Option<Flash>> = Mutex::new(None);
pub static G_OFFSET: Mutex<ThreadModeRawMutex, u32> = Mutex::new(0x00010000);

// Flash memory management functions. 
// These functions handle the writing of data to flash memory, erasing sectors when necessary, and finding the last written offset in flash memory.
pub async fn erase_flash_sector(start_offset: u32) -> Result<(), flash::Error> {
    let mut flash_guard = G_FLASH.lock().await;
    let flash = flash_guard.as_mut().unwrap();

    // Choose sector size based on flash bank1 layout for this STM32 device.
    // Offsets are relative to FLASH base, not absolute addresses.
    let sector_size = if start_offset < 0x0001_0000 {
        16 * 1024
    } else if start_offset < 0x0002_0000 {
        64 * 1024
    } else if start_offset < 0x0008_0000 {
        128 * 1024
    } else {
        return Err(flash::Error::Unaligned);
    };

    let end_offset = start_offset + sector_size;
    info!("Erasing flash sector from {:#08x} to {:#08x}", start_offset, end_offset);
    flash.erase(start_offset, end_offset).await
}

pub async fn find_last_offset() -> Result<u32, flash::Error> {
    info!("Finding last offset in flash memory...");
    let mut flash_guard = G_FLASH.lock().await;
    let flash = flash_guard.as_mut().unwrap();

    let mut offset = 0x0001_0000; // Start of the sector to check
    while offset < 0x0002_0000 { // End of the sector
        let mut buffer: [u8; 4] = [0; 4];
        flash.blocking_read(offset, &mut buffer).unwrap();
        defmt::info!("Checking offset {:#08x}: read signature = {:#08x}", offset, buffer[0] as u32 | (buffer[1] as u32) << 8 | (buffer[2] as u32) << 16 | (buffer[3] as u32) << 24);
        if buffer != [0xde, 0xad, 0xbe, 0xef] { // Signature not found, this is the first empty slot
            return Ok(offset);
        }
        offset += COM_SIZE;
    }
    info!("Flash sector full, erasing entire sector");
    flash.erase(FLASH_START, FLASH_END).await?;
    Ok(FLASH_START)
}

pub async fn set_offset() {
    let local_offset =  find_last_offset().await.unwrap_or_else(|_e| {
        error!("Finding last offset is impossible");
        0x00010000
    });
    let mut offset = G_OFFSET.lock().await;
    *offset = local_offset;
}