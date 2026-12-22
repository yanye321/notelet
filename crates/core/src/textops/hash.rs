//! 哈希算子：MD5、SHA-1、SHA-256。对文本的 UTF-8 字节计算，结果是小写十六进制，只展示、不改文本。

use std::fmt::Write as _;

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};

use super::{OpCategory, OpInput, OpOutput, OpResult, OpScope, ReportItem, TextOp};

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // 写进 String 不会失败。
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn report<D: Digest>(key: &'static str, text: &str) -> OpResult {
    Ok(OpOutput::Report {
        items: vec![ReportItem {
            key,
            value: hex(&D::digest(text.as_bytes())),
        }],
    })
}

macro_rules! hash_op {
    ($name:ident, $id:literal, $digest:ty) => {
        #[doc = concat!("`", $id, "` 摘要。")]
        pub struct $name;

        impl TextOp for $name {
            fn id(&self) -> &'static str {
                $id
            }

            fn label_key(&self) -> &'static str {
                concat!("op.", $id)
            }

            fn category(&self) -> OpCategory {
                OpCategory::Encode
            }

            fn scope(&self) -> OpScope {
                OpScope::Document
            }

            fn report_replaces_input(&self) -> bool {
                true
            }

            fn apply(&self, input: OpInput<'_>) -> OpResult {
                report::<$digest>(concat!("report.", $id), input.text)
            }
        }
    };
}

hash_op!(Md5Hash, "md5", Md5);
hash_op!(Sha1Hash, "sha1", Sha1);
hash_op!(Sha256Hash, "sha256", Sha256);

#[cfg(test)]
mod tests {
    use super::{Md5Hash, Sha1Hash, Sha256Hash};
    use crate::textops::testing::FixedEnv;
    use crate::textops::{OpInput, OpOutput, OpParams, TextOp};

    fn digest(op: &dyn TextOp, text: &str) -> String {
        let output = op
            .apply(OpInput {
                text,
                params: &OpParams::default(),
                env: &FixedEnv,
            })
            .expect("hash");
        match output {
            OpOutput::Report { items } => items[0].value.clone(),
            other => panic!("unexpected output: {other:?}"),
        }
    }

    #[test]
    fn known_digests() {
        assert_eq!(digest(&Md5Hash, "abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            digest(&Sha1Hash, "abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            digest(&Sha256Hash, "abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hashes_utf8_bytes() {
        assert_eq!(digest(&Md5Hash, "中文"), "a7bac2239fcdcb3a067903d8077c4a07");
    }
}
