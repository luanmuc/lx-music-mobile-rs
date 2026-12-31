//! Slint 展示层的数据投影（view model）。
//!
//! 这里只放“把 B27 状态转换成界面文案/数值”的纯函数，不持有 AppController、
//! 不读写 Slint、不发网络请求。页面刷新由 lib.rs 的桥接层调用这些投影后写入属性；
//! 新增页面时优先把格式化/派生显示逻辑放到本模块并补单测。

pub mod player_bar;
