//! 算子的运行环境：当前时间、本地时区与随机源。算子只经这里取，测试时替换为固定值。

use chrono::{DateTime, FixedOffset, Local, Utc};

use super::OpError;

/// 算子可读取的外部状态。
pub trait OpEnv {
    /// 当前时间（UTC）。
    fn now(&self) -> DateTime<Utc>;
    /// 本地时区相对 UTC 的偏移。
    fn local_offset(&self) -> FixedOffset;
    /// 用随机字节填满 `buf`。
    fn fill_random(&self, buf: &mut [u8]) -> Result<(), OpError>;
}

/// 读取系统时钟、系统时区与操作系统随机源的环境。
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemEnv;

impl OpEnv for SystemEnv {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }

    fn local_offset(&self) -> FixedOffset {
        *Local::now().offset()
    }

    fn fill_random(&self, buf: &mut [u8]) -> Result<(), OpError> {
        getrandom::fill(buf).map_err(|_| OpError::new("error.random_unavailable"))
    }
}

#[cfg(test)]
mod tests {
    use super::{OpEnv, SystemEnv};

    #[test]
    fn system_env_fills_random_bytes() {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        SystemEnv.fill_random(&mut a).expect("random");
        SystemEnv.fill_random(&mut b).expect("random");
        assert_ne!(a, b);
    }
}
