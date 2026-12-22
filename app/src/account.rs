//! Secrets of the app (the ChatGPT sign-in, the key for wireless debugging), encrypted with a key that never
//! leaves the phone's key store.

use crate::java::Java;
use jni::{JNIEnv, errors::Result, objects::{JByteArray, JObject, JValue}};
use std::sync::Mutex;

#[derive(Clone, Default, PartialEq)]
pub enum State { #[default] Unknown, Out, Waiting, In, Failed(String) }

pub static STATE: Mutex<State> = Mutex::new(State::Unknown);
const KEY: &str = "sign-in";
const CIPHER: &str = "AES/GCM/NoPadding";

fn keys<'a>(env: &mut JNIEnv<'a>) -> Result<JObject<'a>> {
    let name = env.text("AndroidKeyStore")?;
    let store = env.call_static_method("java/security/KeyStore", "getInstance", "(Ljava/lang/String;)Ljava/security/KeyStore;", &[(&name).into()])?.l()?;
    env.run(&store, "load", "(Ljava/security/KeyStore$LoadStoreParameter;)V", &[(&JObject::null()).into()])?;
    Ok(store)
}

fn key<'a>(env: &mut JNIEnv<'a>, make: bool) -> Result<JObject<'a>> {
    let (store, name) = (keys(env)?, env.text(KEY)?);
    let key = env.call(&store, "getKey", "(Ljava/lang/String;[C)Ljava/security/Key;", &[(&name).into(), (&JObject::null()).into()])?;
    if !key.is_null() || !make { return Ok(key) }
    let strings = |env: &mut JNIEnv<'a>, text: &str| -> Result<JObject<'a>> {
        let text = env.text(text)?;
        Ok(env.new_object_array(1, "java/lang/String", &text)?.into())
    };
    let builder = env.new_object("android/security/keystore/KeyGenParameterSpec$Builder", "(Ljava/lang/String;I)V", &[(&name).into(), JValue::Int(3)])?;
    let (mode, padding) = (strings(env, "GCM")?, strings(env, "NoPadding")?);
    let chain = "([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;";
    env.run(&builder, "setBlockModes", chain, &[(&mode).into()])?;
    env.run(&builder, "setEncryptionPaddings", chain, &[(&padding).into()])?;
    let spec = env.call(&builder, "build", "()Landroid/security/keystore/KeyGenParameterSpec;", &[])?;
    let (aes, provider) = (env.text("AES")?, env.text("AndroidKeyStore")?);
    let maker = env.call_static_method("javax/crypto/KeyGenerator", "getInstance", "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",
        &[(&aes).into(), (&provider).into()])?.l()?;
    env.run(&maker, "init", "(Ljava/security/spec/AlgorithmParameterSpec;)V", &[(&spec).into()])?;
    env.call(&maker, "generateKey", "()Ljavax/crypto/SecretKey;", &[])
}

fn cipher<'a>(env: &mut JNIEnv<'a>) -> Result<JObject<'a>> {
    let name = env.text(CIPHER)?;
    env.call_static_method("javax/crypto/Cipher", "getInstance", "(Ljava/lang/String;)Ljavax/crypto/Cipher;", &[(&name).into()])?.l()
}

fn finish(env: &mut JNIEnv, cipher: &JObject, data: &[u8]) -> Result<Vec<u8>> {
    let data = env.byte_array_from_slice(data)?;
    let out = env.call(cipher, "doFinal", "([B)[B", &[(&data).into()])?;
    env.convert_byte_array(JByteArray::from(out))
}

fn seal(env: &mut JNIEnv, data: &[u8]) -> Result<Vec<u8>> {
    let (key, cipher) = (key(env, true)?, cipher(env)?);
    env.run(&cipher, "init", "(ILjava/security/Key;)V", &[JValue::Int(1), (&key).into()])?;
    let iv = env.call(&cipher, "getIV", "()[B", &[])?;
    let mut out = env.convert_byte_array(JByteArray::from(iv))?;
    out.extend(finish(env, &cipher, data)?);
    Ok(out)
}

fn unseal(env: &mut JNIEnv, data: &[u8]) -> Result<Vec<u8>> {
    let (key, cipher) = (key(env, false)?, cipher(env)?);
    let iv = env.byte_array_from_slice(&data[..12])?;
    let spec = env.new_object("javax/crypto/spec/GCMParameterSpec", "(I[B)V", &[JValue::Int(128), (&iv).into()])?;
    env.run(&cipher, "init", "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V", &[JValue::Int(2), (&key).into(), (&spec).into()])?;
    finish(env, &cipher, &data[12..])
}

pub fn path(env: &mut JNIEnv, context: &JObject, name: &str) -> Result<std::path::PathBuf> {
    let dir = env.call(context, "getFilesDir", "()Ljava/io/File;", &[])?;
    let path = env.call(&dir, "getPath", "()Ljava/lang/String;", &[])?;
    Ok(std::path::PathBuf::from(env.string(path)?.unwrap_or_default()).join(name))
}

pub fn fetch(env: &mut JNIEnv, context: &JObject, name: &str) -> Result<Option<Vec<u8>>> {
    let Ok(data) = std::fs::read(path(env, context, name)?) else { return Ok(None) };
    if data.len() < 28 { return Ok(None) }
    unseal(env, &data).map(Some)
}

pub fn store(env: &mut JNIEnv, context: &JObject, name: &str, data: &[u8]) -> Result<bool> {
    let (data, file) = (seal(env, data)?, path(env, context, name)?);
    let new = file.with_extension("new");
    Ok(std::fs::write(&new, data).and_then(|_| std::fs::rename(&new, file)).is_ok())
}

pub fn forget(env: &mut JNIEnv, context: &JObject, name: &str) -> Result<()> {
    let _ = std::fs::remove_file(path(env, context, name)?);
    Ok(())
}
