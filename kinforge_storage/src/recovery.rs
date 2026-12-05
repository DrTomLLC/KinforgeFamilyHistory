//! Immutable, deduplicated recovery points; ordinary backups remain SQLite.
use crate::backup;
use kinforge_core::{KinforgeError,KinforgeResult};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf}};

const CHUNK:usize=65536;
const MAX_MANIFEST:u64=64*1024*1024;
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest{version:u32,bytes:u64,sha256:String,chunks:Vec<String>}
fn invalid(s:impl Into<String>)->KinforgeError{KinforgeError::Storage(s.into())}
fn digest(bytes:&[u8])->String{format!("{:x}",Sha256::digest(bytes))}
fn valid_hash(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn real_directory(path:&Path)->KinforgeResult<()>{
    fs::create_dir_all(path)?;
    if !fs::symlink_metadata(path)?.file_type().is_dir(){return Err(invalid("Recovery directory must be a real directory"));}
    Ok(())
}
fn regular(path:&Path)->KinforgeResult<u64>{
    let m=fs::symlink_metadata(path)?;
    if !m.file_type().is_file(){return Err(invalid("Recovery object must be a regular file"));}
    Ok(m.len())
}
fn root(path:&Path)->&Path{path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."))}
fn lock(dir:&Path)->KinforgeResult<fs::File>{
    real_directory(dir)?;
    let path=dir.join(".recovery.lock");
    if path.try_exists()?{regular(&path)?;}
    let file=fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    file.try_lock().map_err(|e|invalid(format!("Recovery store busy: {e}")))?;
    Ok(file)
}
struct Temporary(PathBuf);
impl Drop for Temporary{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
fn read_chunk(path:&Path,expected:&str,len:usize)->KinforgeResult<Vec<u8>>{
    if regular(path)?!=len as u64{return Err(invalid("Recovery chunk length mismatch"));}
    let mut bytes=Vec::with_capacity(len);
    fs::File::open(path)?.take(len as u64+1).read_to_end(&mut bytes)?;
    if bytes.len()!=len||digest(&bytes)!=expected{return Err(invalid("Recovery chunk SHA-256 mismatch"));}
    Ok(bytes)
}
fn load_manifest(path:&Path)->KinforgeResult<Manifest>{
    if regular(path)?>MAX_MANIFEST{return Err(invalid("Recovery manifest too large"));}
    let mut bytes=Vec::new();
    fs::File::open(path)?.take(MAX_MANIFEST+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>MAX_MANIFEST{return Err(invalid("Recovery manifest too large"));}
    let m:Manifest=serde_json::from_slice(&bytes).map_err(|e|invalid(e.to_string()))?;
    if m.version!=1||m.bytes==0||!valid_hash(&m.sha256)||m.chunks.len() as u64!=m.bytes.div_ceil(CHUNK as u64)
        ||m.chunks.iter().any(|s|!valid_hash(s)){return Err(invalid("Invalid recovery manifest"));}
    Ok(m)
}
pub fn is_recovery_point(path:&Path)->bool{
    path.extension().is_some_and(|s|s=="kfr")&&backup::is_snapshot_name(&path.with_extension("db"))
}

/// Capture a verified committed SQLite image. Never overwrite existing chunks.
/// A published manifest references only flushed, checked objects.
pub fn capture(source:&Path,dir:&Path)->KinforgeResult<PathBuf>{
    let _lock=lock(dir)?;
    let chunks=dir.join("chunks");
    real_directory(&chunks)?;
    let temp=Temporary(dir.join(format!(".capture-{}.db",uuid::Uuid::new_v4())));
    backup::snapshot_file(source,&temp.0)?;
    let size=regular(&temp.0)?;
    let mut input=fs::File::open(&temp.0)?;
    let mut whole=Sha256::new();
    let mut hashes=Vec::new();
    let mut remaining=size;
    struct NewObjects{paths:Vec<PathBuf>,published:bool}
    impl Drop for NewObjects{fn drop(&mut self){if !self.published{for p in &self.paths{let _=fs::remove_file(p);}}}}
    let mut new=NewObjects{paths:Vec::new(),published:false};
    while remaining>0{
        let n=remaining.min(CHUNK as u64) as usize;
        let mut bytes=vec![0;n];
        input.read_exact(&mut bytes)?;
        whole.update(&bytes);
        let hash=digest(&bytes);
        let path=chunks.join(&hash);
        if !path.try_exists()?{
            backup::publish_new_file(&path,|f|{f.write_all(&bytes)?;Ok(())})?;
            new.paths.push(path.clone());
        }
        read_chunk(&path,&hash,n)?;
        hashes.push(hash);
        remaining-=n as u64;
    }
    if input.read(&mut [0])?!=0{return Err(invalid("Recovery snapshot changed during capture"));}
    drop(input);
    let manifest=Manifest{version:1,bytes:size,sha256:format!("{:x}",whole.finalize()),chunks:hashes};
    let bytes=serde_json::to_vec(&manifest).map_err(|e|invalid(e.to_string()))?;
    if bytes.len() as u64>MAX_MANIFEST{return Err(invalid("Recovery manifest exceeds limit"));}
    let path=backup::new_snapshot_path(dir).with_extension("kfr");
    let result=backup::publish_new_file(&path,|f|{f.write_all(&bytes)?;Ok(())});
    // If publication fails after creating a link, preserve referenced objects.
    if result.is_ok()||path.exists(){new.published=true;}
    result?;
    Ok(path)
}

/// Restore a point into an absent standalone SQLite database, verifying both
/// chunk and full-image hashes and the normal SQLite integrity checks.
pub fn restore(point:&Path,destination:&Path)->KinforgeResult<()>{
    let dir=root(point);
    let _lock=lock(dir)?;
    let chunks=dir.join("chunks");
    if !fs::symlink_metadata(&chunks)?.file_type().is_dir(){return Err(invalid("Missing recovery chunk directory"));}
    let m=load_manifest(point)?;
    let temp=Temporary(root(destination).join(format!(".restore-{}.db",uuid::Uuid::new_v4())));
    let mut out=fs::OpenOptions::new().write(true).create_new(true).open(&temp.0)?;
    let mut whole=Sha256::new();
    let mut remaining=m.bytes;
    for hash in &m.chunks{
        let n=remaining.min(CHUNK as u64) as usize;
        let bytes=read_chunk(&chunks.join(hash),hash,n)?;
        out.write_all(&bytes)?;
        whole.update(&bytes);
        remaining-=n as u64;
    }
    if remaining!=0||format!("{:x}",whole.finalize())!=m.sha256{return Err(invalid("Recovery snapshot SHA-256 mismatch"));}
    out.sync_all()?;
    drop(out);
    backup::restore_to_new_file(&temp.0,destination)
}
#[derive(Debug)]
pub struct RecoveryPoint{pub path:PathBuf,pub logical_bytes:u64}
#[derive(Debug,Default)]
pub struct RecoveryUsage{pub points:Vec<RecoveryPoint>,pub stored_bytes:u64,pub logical_bytes:u64}
/// Stored file lengths count each chunk once. Never prune published points.
pub fn usage(dir:&Path)->KinforgeResult<RecoveryUsage>{
    let mut result=RecoveryUsage::default();
    if !dir.try_exists()?{return Ok(result);}
    let _lock=lock(dir)?;
    for entry in fs::read_dir(dir)?{
        let entry=entry?;
        let path=entry.path();
        if !entry.file_type()?.is_file(){continue;}
        if is_recovery_point(&path)||backup::is_snapshot_name(&path){
            let stored=regular(&path)?;
            let logical=if is_recovery_point(&path){load_manifest(&path)?.bytes}else{stored};
            result.stored_bytes=result.stored_bytes.checked_add(stored).ok_or_else(||invalid("Recovery size overflow"))?;
            result.logical_bytes=result.logical_bytes.checked_add(logical).ok_or_else(||invalid("Recovery size overflow"))?;
            result.points.push(RecoveryPoint{path,logical_bytes:logical});
        }
    }
    let chunks=dir.join("chunks");
    if chunks.try_exists()?{
        if !fs::symlink_metadata(&chunks)?.file_type().is_dir(){return Err(invalid("Invalid recovery chunk directory"));}
        for entry in fs::read_dir(chunks)?{
            let entry=entry?;
            if entry.file_name().to_str().is_some_and(valid_hash){
                result.stored_bytes=result.stored_bytes.checked_add(regular(&entry.path())?).ok_or_else(||invalid("Recovery size overflow"))?;
            }
        }
    }
    result.points.sort_by(|a,b|b.path.cmp(&a.path));
    Ok(result)
}
