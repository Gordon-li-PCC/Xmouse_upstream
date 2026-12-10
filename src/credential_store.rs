//! Device-bound storage for account credentials.
//!
//! Windows credentials are protected with DPAPI and additional entropy derived
//! from the SMBIOS system UUID and the processor vendor/model signature. Neither
//! hardware value is written to disk or sent over the network.

use anyhow::{anyhow, Result};

#[cfg(windows)]
pub fn protect(plain: &[u8]) -> Result<Vec<u8>> {
    dpapi::transform(plain, true)
}

#[cfg(windows)]
pub fn unprotect(cipher: &[u8]) -> Result<Vec<u8>> {
    dpapi::transform(cipher, false)
}

#[cfg(not(windows))]
pub fn protect(_: &[u8]) -> Result<Vec<u8>> {
    Err(anyhow!("Encrypted credential storage is available on Windows only"))
}

#[cfg(not(windows))]
pub fn unprotect(_: &[u8]) -> Result<Vec<u8>> {
    Err(anyhow!("Encrypted credential storage is available on Windows only"))
}

#[cfg(windows)]
mod dpapi {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::ptr::null;
    use windows_sys::Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
            CRYPTPROTECT_UI_FORBIDDEN,
        },
        System::SystemInformation::GetSystemFirmwareTable,
    };

    const MAGIC: &[u8; 8] = b"XSPCRED1";

    fn hardware_entropy() -> Result<[u8; 32]> {
        let uuid = system_uuid()?;
        let cpu = cpu_identity()?;
        let mut hash = Sha256::new();
        hash.update(b"XStreamPad/device-bound-credentials/v1\0");
        hash.update(uuid);
        hash.update(cpu);
        Ok(hash.finalize().into())
    }

    fn system_uuid() -> Result<[u8; 16]> {
        // The provider signature is the four-character code interpreted in
        // network/display order (RSMB = 0x52534D42), not little-endian bytes.
        let provider = u32::from_be_bytes(*b"RSMB");
        let size = unsafe { GetSystemFirmwareTable(provider, 0, std::ptr::null_mut(), 0) };
        if size < 8 {
            return Err(anyhow!("Windows did not provide the SMBIOS system table"));
        }
        let mut table = vec![0u8; size as usize];
        let read = unsafe {
            GetSystemFirmwareTable(
                provider,
                0,
                table.as_mut_ptr(),
                table.len() as u32,
            )
        } as usize;
        table.truncate(read.min(table.len()));
        if table.len() < 8 {
            return Err(anyhow!("The SMBIOS system table is incomplete"));
        }
        let data = &table[8..];
        let mut offset = 0usize;
        while offset + 4 <= data.len() {
            let ty = data[offset];
            let length = data[offset + 1] as usize;
            if length < 4 || offset + length > data.len() {
                break;
            }
            if ty == 1 && length >= 24 {
                let uuid: [u8; 16] = data[offset + 8..offset + 24]
                    .try_into()
                    .expect("checked SMBIOS UUID length");
                if uuid.iter().any(|byte| *byte != 0)
                    && uuid.iter().any(|byte| *byte != 0xff)
                {
                    return Ok(uuid);
                }
                return Err(anyhow!("The motherboard does not report a usable SMBIOS UUID"));
            }

            // SMBIOS strings are NUL terminated; the second NUL ends a record.
            let mut end = offset + length;
            while end + 1 < data.len() {
                if data[end] == 0 && data[end + 1] == 0 {
                    end += 2;
                    break;
                }
                end += 1;
            }
            offset = end;
        }
        Err(anyhow!("The motherboard UUID was not found in SMBIOS"))
    }

    fn cpu_identity() -> Result<Vec<u8>> {
        #[cfg(target_arch = "x86_64")]
        {
            use std::arch::x86_64::__cpuid;
            let vendor = __cpuid(0);
            let mut id = Vec::with_capacity(64);
            id.extend_from_slice(&vendor.ebx.to_le_bytes());
            id.extend_from_slice(&vendor.edx.to_le_bytes());
            id.extend_from_slice(&vendor.ecx.to_le_bytes());
            let signature = __cpuid(1).eax;
            id.extend_from_slice(&signature.to_le_bytes());
            let maximum = __cpuid(0x8000_0000).eax;
            if maximum >= 0x8000_0004 {
                for leaf in 0x8000_0002..=0x8000_0004 {
                    let value = __cpuid(leaf);
                    id.extend_from_slice(&value.eax.to_le_bytes());
                    id.extend_from_slice(&value.ebx.to_le_bytes());
                    id.extend_from_slice(&value.ecx.to_le_bytes());
                    id.extend_from_slice(&value.edx.to_le_bytes());
                }
            }
            return Ok(id);
        }
        #[cfg(not(target_arch = "x86_64"))]
        Err(anyhow!("Device-bound credential storage needs an x64 processor"))
    }

    pub(super) fn transform(input: &[u8], encrypt: bool) -> Result<Vec<u8>> {
        let entropy = hardware_entropy()?;
        let mut payload = Vec::with_capacity(MAGIC.len() + input.len());
        let source = if encrypt {
            payload.extend_from_slice(MAGIC);
            payload.extend_from_slice(input);
            payload.as_slice()
        } else {
            input
        };
        let input_blob = CRYPT_INTEGER_BLOB {
            cbData: source.len() as u32,
            pbData: source.as_ptr() as *mut u8,
        };
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: entropy.len() as u32,
            pbData: entropy.as_ptr() as *mut u8,
        };
        let mut output_blob = CRYPT_INTEGER_BLOB::default();
        let ok = unsafe {
            if encrypt {
                CryptProtectData(
                    &input_blob,
                    null(),
                    &entropy_blob,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output_blob,
                )
            } else {
                CryptUnprotectData(
                    &input_blob,
                    std::ptr::null_mut(),
                    &entropy_blob,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output_blob,
                )
            }
        };
        if ok == 0 {
            return Err(anyhow!("Windows could not decrypt this credential file for this user and device: {}", std::io::Error::last_os_error()));
        }
        let output = unsafe {
            let result = std::slice::from_raw_parts(output_blob.pbData, output_blob.cbData as usize).to_vec();
            LocalFree(output_blob.pbData as HLOCAL);
            result
        };
        if encrypt {
            Ok(output)
        } else if output.starts_with(MAGIC) {
            Ok(output[MAGIC.len()..].to_vec())
        } else {
            Err(anyhow!("Credential file contents are invalid"))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn round_trips_only_with_the_current_device_entropy() {
            let clear = br#"{"access_token":"secret","refresh_token":"refresh"}"#;
            let protected = transform(clear, true).unwrap();
            assert_ne!(protected, clear);
            assert_eq!(transform(&protected, false).unwrap(), clear);
            let mut damaged = protected;
            damaged[0] ^= 0x80;
            assert!(transform(&damaged, false).is_err());
        }
    }
}
