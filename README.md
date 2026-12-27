<div align="center">

<img src="assets/ui/icon_brand.png" alt="TriHienKun Laucher" width="96" />

# TriHienKun Laucher

**Trình khởi chạy Minecraft đa nền tảng, Kho Modpack 5 nguồn, Máy chủ cục bộ 10 lõi, Phòng chơi Online xuyên mạng & Phím ảo chuẩn Bedrock — viết thuần Rust.**

[![Build & Release](https://img.shields.io/github/actions/workflow/status/PhamTriHien/TriHienKun_Laucher/release.yml?branch=main&style=flat-square&label=build&logo=githubactions&logoColor=white)](https://github.com/PhamTriHien/TriHienKun_Laucher/actions/workflows/release.yml)
[![Latest Release](https://img.shields.io/github/v/release/PhamTriHien/TriHienKun_Laucher?style=flat-square&label=release&logo=github&color=10B981)](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS%20%7C%20Android-0EA5E9?style=flat-square)](#tai-xuong)
[![Pure Rust](https://img.shields.io/badge/Rust%202021-0%20C%2FC%2B%2B-DEA584?style=flat-square&logo=rust&logoColor=white)](#cau-truc-ma-nguon)
[![License](https://img.shields.io/badge/license-MIT-2563EB?style=flat-square)](LICENSE)

<p>
  <a href="#tai-xuong">Tải xuống</a> ·
  <a href="#tinh-nang">Tính năng nổi bật</a> ·
  <a href="#giao-dien">Toàn cảnh giao diện</a> ·
  <a href="#tren-android">Android &amp; Phím Bedrock</a> ·
  <a href="#cau-truc-ma-nguon">Kiến trúc</a> ·
  <a href="#tu-bien-dich">Tự biên dịch</a> ·
  <a href="#tai-lieu">Tài liệu</a>
</p>

</div>

<p align="center">
  <img src="docs/screenshots/desktop-home.png" alt="TriHienKun Laucher — Trang chủ và Quản lý Profile" width="100%" />
  <br />
  <sub><b>Trang chủ &amp; Quản lý Profile</b> — Kết xuất nhân vật 3D thời gian thực bằng GPU, 9 thẻ quản trị chuyên sâu và giao diện thuần Rust không dùng Electron/WebView.</sub>
</p>

---

<a id="tai-xuong"></a>

## Tải xuống

Tải gói phát hành mới nhất được biên dịch tự động trên CI tại [**GitHub Releases**](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest):

| Nền tảng | Kiến trúc / Yêu cầu | Gói cài đặt trực tiếp | Ghi chú |
| :--- | :--- | :--- | :--- |
| **Windows** | Windows 10 / 11 (`x64`) | [`trihienkun-laucher-windows-x64.exe`](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest/download/trihienkun-laucher-windows-x64.exe) | Tệp thực thi đơn portable, tự cập nhật an toàn có sao lưu |
| **Android** | Android 9.0+ (`arm64-v8a`) | [`trihienkun-laucher-android-arm64.apk`](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest/download/trihienkun-laucher-android-arm64.apk) | Thư viện `.so` căn chỉnh `16 KB`, hỗ trợ cập nhật trực tiếp qua `PackageInstaller` |
| **Linux** | `x86_64` | [`trihienkun-laucher-linux-x64`](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest/download/trihienkun-laucher-linux-x64) | Nhị phân gốc cho Debian/Ubuntu/Arch/Fedora |
| **Linux** | `aarch64` (`ARM64`) | [`trihienkun-laucher-linux-arm64`](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest/download/trihienkun-laucher-linux-arm64) | Hỗ trợ máy tính nhúng & laptop ARM64 |
| **macOS** | Apple Silicon (`arm64`) | [`trihienkun-laucher-macos-arm64`](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest/download/trihienkun-laucher-macos-arm64) | Kết xuất GPU gốc qua Metal |
| **macOS** | Intel (`x64`) | [`trihienkun-laucher-macos-x64`](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest/download/trihienkun-laucher-macos-x64) | Tương thích máy Mac Intel |
| **Xác thực tệp** | Toàn bộ nền tảng | [`SHA256SUMS.txt`](https://github.com/PhamTriHien/TriHienKun_Laucher/releases/latest/download/SHA256SUMS.txt) | Bảng mã băm `SHA-256` thống nhất cho cả 6 gói phát hành |

> [!TIP]
> **Tự động cập nhật tích hợp sẵn**: Ứng dụng tự kiểm tra bản phát hành mới bằng `ETag` (`304 Not Modified`), hỗ trợ nối tải dở HTTP `Range` (`206 Partial Content`), bắt buộc đối chiếu `SHA-256` và tự áp dụng an toàn trên cả Windows lẫn Android.

---

<a id="tinh-nang"></a>

## Tính năng nổi bật

| Phân hệ | Khả năng cốt lõi |
| :--- | :--- |
| **Profile & Mod Loader** | Chạy song song **Vanilla, Fabric, Quilt, Forge (`1.7.10+` & `ForgeBootstrap`) và NeoForge**; **9 thẻ quản trị** (`Cài đặt chung`, `Mods`, `Shaders`, `Resource Packs`, `Thế giới`, `Tệp tin`, `Server yêu thích + QuickPlay`, `Nhật ký`, `Thống kê Voxel 3D`), nhân bản Profile, đề xuất mod tối ưu theo phiên bản MC và chẩn đoán sửa Crash 1 chạm. |
| **Kho nội dung 5 nguồn & Git Modpack** | Tìm kiếm, tải và cập nhật hàng loạt Modpack, Mod, Shader, Resource Pack và Plugin từ **Modrinth, CurseForge, FTB Modpacks, Technic và Spiget**; nhập tệp `.mrpack` / `.zip` cục bộ; **Clone & đồng bộ Modpack trực tiếp từ nhánh Git** qua manifest kiểm chứng `SHA-256` cho cả Client và Server. |
| **Đồng bộ Mod FTP qua 1 Key** | Chia sẻ toàn bộ thư mục mod giữa các máy bằng duy nhất **1 Key (`thkftp1_...`)**; tự ưu tiên mạng LAN tốc độ cao (`700 ms`) trước khi chuyển tiếp đường hầm P2P QUIC (`iroh`), chỉ tải mod thay đổi qua `SHA-256`, nối tải dở bằng `REST`, tự điều chỉnh tốc độ & số kết nối song song (`AIMD`) theo băng thông từng máy và tạo Profile khớp chỉ 1 chạm. |
| **Máy chủ cục bộ (10 lõi, 6 thẻ)** | Khởi tạo **Paper, Purpur, Folia, Vanilla, Fabric, Forge, NeoForge, Arclight, Mohist và SpongeVanilla** từ 4 nguồn (Lõi chuẩn, Cloud Modpack, `.mrpack`/`.zip` hoặc Profile có sẵn); theo dõi **CPU/SoC, số lõi thực dùng, RAM, TPS/MSPT, Ping nội bộ & công khai**; chỉnh `server.properties` trực quan, phân quyền OP/Whitelist/Ban và đẩy lên Hosting qua **FTP/FTPS**. |
| **Phòng Online (`thk1_...`) & LAN** | Tạo và vào **Phòng chơi Online xuyên CGNAT & tường lửa** không cần mở cổng Modem nhờ đường hầm P2P `iroh` (giữ mã phòng cố định cho từng máy chủ); quét `Open to LAN`, cầu nối IPv4/IPv6 + UPnP IGD, đường hầm `bore.pub` và nút **Vào Game Ngay** (`QuickPlay`). |
| **Tài khoản, Studio 3D & Model 3D** | Đăng nhập **Microsoft OAuth2** (Mã thiết bị, Trình duyệt PKCE, Loopback PKCE Azure Client ID riêng + đồng bộ/tải Skin & Cape lên Mojang Cloud) và **Offline** (máy chủ Yggdrasil cục bộ `authlib-injector`); kết xuất nhân vật 3D thời gian thực bằng `wgpu` (**MSAA 4x** trên Desktop), hỗ trợ nhập & xem trước **Mô hình 3D tùy chỉnh** (**CPM** `.cpmmodel`, **Figura** `.bbmodel`/`.zip`, **YSM** `.ysm`/`.zip`) kèm tự động cài mod Modrinth tương ứng khi vào game. |
| **Android gốc & Phím ảo Bedrock** | Chạy trực tiếp Minecraft Java trên Android ARM64 với cầu nối JNI/Bionic thuần Rust (`thk-android-ffi`), bộ kết xuất **Holy-GL4ES** / **MobileGlues**, xoay 4 chiều tự do, vùng an toàn viền camera và dịch vụ giữ mạng chạy ngầm; **Phím ảo chuẩn Minecraft Bedrock** gồm **3 bộ cài sẵn** (`Joystick 1.20+`, `D-Pad + Nút`, `Classic Touch`), **14 biểu tượng vector Bedrock**, hotbar 9 ô, Chuột Ảo, Bàn phím Ảo và trình **`Edit Phím`** trực tiếp (`Đổi Nhảy/Ngồi`, lưới 10×10, cỡ/độ mờ/phím GLFW). |
| **Java tự động & Giao diện gốc** | Tự động nhận diện và tải **GraalVM 17 / 21 / 25** (giữ **Java 8** cho `MC <= 1.16.5`), Mojang JRE, Adoptium Temurin, Azul Zulu và OpenJDK ARM64 Bionic; **Chủ đề Sáng / Tối (`Cobalt Dusk`)**, 6 màu nhấn, cỡ chữ tự do `50%–200%`, song ngữ **Tiếng Việt / English**, **Đa cửa sổ Desktop**, khay hệ thống và chế độ **Siêu tiết kiệm RAM**. |

---

<a id="giao-dien"></a>

## Toàn cảnh giao diện

Toàn bộ ảnh giao diện dưới đây được kết xuất trực tiếp từ bộ dựng đồ họa `wgpu` của **TriHienKun Laucher `v1.0.20`** với bộ tài sản **RPG thủ công 9-slice** kết hợp 8 cảnh nền thế giới Minecraft RPG 4K tự luân phiên mượt (cùng ảnh chạy Forge thực tế trên thiết bị Android).

### 1. Trang chủ, Quản trị Profile & Chế độ tối

Quản lý nhiều Profile song song với 9 thẻ công cụ độc lập, đề xuất tự động bộ mod tối ưu FPS, trình duyệt tệp an toàn (`SafePath`), biểu đồ giờ chơi Voxel 3D và chuyển đổi tức thì sang giao diện tối **Obsidian Citadel**.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-create-profile.png" alt="Tạo Profile mới và Đề xuất tối ưu" width="100%" />
      <p align="center"><sub><b>Tạo Profile mới</b> — Chọn phiên bản MC, Mod Loader, RAM &amp; đề xuất mod tối ưu</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-profile-mods.png" alt="Quản lý Mods và Cập nhật hàng loạt" width="100%" />
      <p align="center"><sub><b>Quản lý Mods</b> — Ảo hóa hàng trăm mod, bật/tắt nhanh, kiểm tra cập nhật &amp; Đồng bộ FTP</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-profile-files.png" alt="Quản lý tệp tin và sửa cấu hình" width="100%" />
      <p align="center"><sub><b>Quản lý tệp tin</b> — Duyệt cây thư mục an toàn, sửa cấu hình trực tiếp &amp; nén/giải nén ZIP</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-profile-stats.png" alt="Thống kê giờ chơi Voxel 3D" width="100%" />
      <p align="center"><sub><b>Thống kê giờ chơi</b> — Tổng thời lượng, số phiên, số lần crash &amp; biểu đồ Voxel 3D 14 ngày</sub></p>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/desktop-dark-mode.png" alt="Chế độ tối Cobalt Dusk" width="100%" />
  <br />
  <sub><b>Chế độ tối Obsidian Citadel</b> — Khung đá obsidian chạm khắc, viền đồng cổ và nút bấm kim loại mờ tối ưu độ tương phản ban đêm.</sub>
</p>

---

### 2. Kho Modpack 5 nguồn, Git Modpack & Đồng bộ Mod FTP 1 Key

Khám phá và cài đặt trực tiếp Modpack, Mod, Shader, Resource Pack từ Cloud, clone kho Modpack từ nhánh Git có kiểm chứng `SHA-256`, hoặc chia sẻ thư mục mod trực tiếp giữa các máy chỉ bằng 1 Key duy nhất.

<p align="center">
  <img src="docs/screenshots/desktop-modpacks.png" alt="Kho Modpack và Nội dung trực tuyến" width="100%" />
  <br />
  <sub><b>Kho Modpack &amp; Nội dung trực tuyến</b> — Tích hợp Modrinth, CurseForge, FTB Modpacks &amp; Technic với bộ lọc đa tiêu chí và chế độ xem Lưới / Danh sách.</sub>
</p>

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-modpack-detail.png" alt="Chi tiết gói và danh sách phiên bản" width="100%" />
      <p align="center"><sub><b>Chi tiết gói &amp; Phiên bản</b> — Lọc nhanh theo Loader, phiên bản Minecraft và kênh Release/Beta/Alpha</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-modpack-install.png" alt="Trạm cài đặt Modpack cho Profile hoặc Máy chủ" width="100%" />
      <p align="center"><sub><b>Trạm Cài Đặt Modpack 3D</b> — Cài vào Profile chơi game hoặc dựng thẳng Máy chủ cục bộ</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-git-modpack.png" alt="Clone và đồng bộ Git Modpack" width="100%" />
      <p align="center"><sub><b>Clone &amp; Đồng bộ Git Modpack</b> — Phân tích manifest SHA-256, tự động phát hiện cập nhật trước khi vào game</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-mod-sync.png" alt="Đồng bộ Mod FTP qua 1 Key" width="100%" />
      <p align="center"><sub><b>Đồng bộ Mod FTP qua 1 Key</b> — Tạo mã <code>thkftp1_...</code>, ưu tiên LAN + P2P QUIC &amp; tự cân bằng tốc độ theo mạng</sub></p>
    </td>
  </tr>
</table>

---

### 3. Quản trị Máy chủ cục bộ chuyên dụng (10 lõi, 6 thẻ)

Vận hành máy chủ Minecraft ngay trên máy tính hoặc điện thoại Android mà không cần dòng lệnh: từ tạo máy chủ 4 chế độ, theo dõi Console & hiệu năng trực tiếp, cài Plugin/Mod, chỉnh `server.properties` trực quan đến mở Phòng Online cố định và đẩy Hosting FTP/FTPS.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-servers.png" alt="Bảng điều khiển Console máy chủ" width="100%" />
      <p align="center"><sub><b>Bảng điều khiển Console</b> — Nhật ký trực tiếp, lịch sử lệnh <code>↑/↓</code>, gợi ý <code>Tab</code> &amp; tách cửa sổ Console</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-server-create.png" alt="Tạo máy chủ cục bộ 4 chế độ 10 lõi" width="100%" />
      <p align="center"><sub><b>Tạo Máy chủ cục bộ</b> — 10 lõi chuyên dụng, tạo từ Cloud/Archive/Profile &amp; đề xuất mod tối ưu</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-server-addons.png" alt="Plugins và Mods máy chủ" width="100%" />
      <p align="center"><sub><b>Plugins &amp; Mods máy chủ</b> — Quản lý tệp <code>.jar</code> và cài trực tiếp từ Modrinth, CurseForge, Spiget</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-server-config.png" alt="Cấu hình Server và server.properties trực quan" width="100%" />
      <p align="center"><sub><b>Cấu hình Server</b> — Thông số CPU hệ thống, tùy chỉnh JVM &amp; công tắc trực quan <code>server.properties</code></sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-server-players.png" alt="Quản trị người chơi và phân quyền" width="100%" />
      <p align="center"><sub><b>Người chơi &amp; Quyền</b> — Luật chơi, thao tác nhanh người chơi, OP cấp 1–4, Whitelist &amp; danh sách cấm</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-server-network.png" alt="Mở cổng mạng, Phòng Online và FTP/FTPS" width="100%" />
      <p align="center"><sub><b>Mạng &amp; Triển khai</b> — Mã Phòng Online cố định <code>thk1_...</code>, địa chỉ LAN &amp; triển khai Hosting FTP/FTPS</sub></p>
    </td>
  </tr>
</table>

---

### 4. Tài khoản, Studio Nhân vật 3D, Phòng Online & Hệ thống

Xác thực Microsoft / Offline, tùy biến Skin, Cape, Elytra và **Custom 3D Player Model** (**CPM / Figura / YSM**) ngay trên sân khấu `wgpu` 3D; tạo phòng chơi Online xuyên tường lửa; quản lý Java tối ưu GraalVM và tự động cập nhật xác thực `SHA-256`.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-accounts-3d.png" alt="Tài khoản, Studio nhân vật 3D và Model 3D tùy chỉnh" width="100%" />
      <p align="center"><sub><b>Tài khoản &amp; Studio 3D</b> — Microsoft OAuth2 / Offline Yggdrasil, Skin/Cape/Elytra &amp; nhập <b>Model 3D</b> (CPM/Figura/YSM)</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-lan-host.png" alt="Chia sẻ LAN và Phòng Online xuyên CGNAT" width="100%" />
      <p align="center"><sub><b>Chia sẻ LAN &amp; Phòng Online</b> — Quét thế giới LAN, tạo/vào Mã Phòng <code>thk1_...</code> không cần mở cổng Modem</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-java-manager.png" alt="Quản lý Java tự động GraalVM và Mojang JRE" width="100%" />
      <p align="center"><sub><b>Quản lý Java tự động</b> — Tối ưu GraalVM 17/21/25, Mojang JRE, Adoptium Temurin &amp; Azul Zulu</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-settings.png" alt="Cài đặt hệ thống và cá nhân hóa" width="100%" />
      <p align="center"><sub><b>Cài đặt Hệ thống</b> — Song ngữ VI/EN, chủ đề, 6 màu nhấn, cỡ chữ, khay hệ thống &amp; Siêu tiết kiệm RAM</sub></p>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/desktop-updater.png" alt="Bộ nhớ đệm, dữ liệu phục hồi và Tự động cập nhật SHA-256" width="82%" />
  <br />
  <sub><b>Lưu trữ &amp; Tự động cập nhật</b> — Dọn dẹp bộ nhớ đệm an toàn, kiểm tra dữ liệu phục hồi và cập nhật tự động xác thực <code>SHA-256</code>.</sub>
</p>

---

<a id="tren-android"></a>

## Trên Android & Phím ảo chuẩn Minecraft Bedrock

Giao diện tự động thích ứng bố cục màn hình dọc (Thanh công cụ đỉnh + Thanh Dock đáy + Ngăn kéo bộ lọc) và màn hình ngang chơi game có vùng an toàn tránh camera đục lỗ / thanh cử chỉ, kết hợp bộ **Phím ảo chuẩn Minecraft Bedrock** tùy biến hoàn toàn.

<table>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/screenshots/android-home.png" alt="Trang chủ Android bố cục dọc" width="100%" />
      <p align="center"><sub><b>Trang chủ dọc</b> — Khởi chạy nhanh, xem 3D &amp; đủ 9 thẻ Profile</sub></p>
    </td>
    <td width="33%" valign="top">
      <img src="docs/screenshots/android-modpacks.png" alt="Kho Modpack Android bố cục dọc" width="100%" />
      <p align="center"><sub><b>Kho Modpack dọc</b> — Duyệt &amp; cài gói trực tiếp trên điện thoại</sub></p>
    </td>
    <td width="33%" valign="top">
      <img src="docs/screenshots/android-accounts-3d.png" alt="Studio Skin và Model 3D trên Android" width="100%" />
      <p align="center"><sub><b>Studio 3D di động</b> — Xoay 360°, đổi Skin, Cape, Elytra &amp; Model 3D</sub></p>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/android-bedrock-controls.png" alt="Phím ảo chuẩn Minecraft Bedrock Joystick 1.20+" width="100%" />
      <p align="center"><sub><b>Phím ảo chuẩn Bedrock (<code>Joystick 1.20+</code>)</b> — 14 biểu tượng vector Bedrock, Hotbar 9 ô, Chuột/Bàn phím ảo &amp; nút menu nổi tròn</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/android-bedrock-editor.png" alt="Trình tùy chỉnh Edit Phím Bedrock" width="100%" />
      <p align="center"><sub><b>Trình <code>Edit Phím</code> trực tiếp</b> — 3 bộ cài sẵn (<code>Joystick 1.20+</code>, <code>D-Pad + Nút</code>, <code>Classic Touch</code>), <code>Đổi Nhảy/Ngồi</code>, lưới căn 10×10 &amp; gán phím GLFW</sub></p>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/android-ingame.png" alt="Chạy Minecraft Forge 1.19.2 trực tiếp trên Android ARM64" width="100%" />
  <br />
  <sub><b>Thực tế trên thiết bị Android ARM64</b> — Khởi chạy mượt mà gói modpack <i>Forge 1.19.2</i> trực tiếp bằng cầu nối JVM/LWJGL3 thuần Rust.</sub>
</p>

---

<a id="cau-truc-ma-nguon"></a>

## Kiến trúc & Cấu trúc mã nguồn

Dự án được tổ chức theo mô hình **Cargo Workspace 10 crates** (**`104` tệp Rust**, **`0` tệp C/C++**, **`109` tài sản giao diện RPG & 4K nhúng trực tiếp** gồm 79 biểu tượng, 6 nút bấm kim loại/đá mờ, 16 khung panel/slot/thanh tiến trình 9-slice và 8 cảnh thế giới Minecraft RPG 4K tự luân phiên, cùng **`15` tệp vỏ `.java` mỏng** trên Android):

- **An toàn bộ nhớ nghiêm ngặt**: Toàn bộ **9 crates cốt lõi** áp dụng `#![deny(unsafe_code)]`; mọi tương tác FFI/JNI cấp thấp trên Android (`mallopt`, `dlopen`/`dlsym`, `JNI_CreateJavaVM`, cầu nối `:game` và overlay) đều được cô lập vào `crates/thk-android-ffi` kèm bọc `std::panic::catch_unwind`.
- **Đồ họa GPU & Runtime bất đồng bộ gốc**: Giao diện dựng trên `eframe 0.37` / `egui 0.37` / `wgpu 30` (DX12, Vulkan, Metal, OpenGL ES 3), toàn bộ mạng HTTP/2, QUIC P2P (`iroh`), FTP, SQLite `WAL` và quản lý tiến trình chạy bất đồng bộ trên `tokio` không chặn khung hình UI.

```mermaid
flowchart TD
    APP["thk-app\nGiao diện Desktop & Android · fx3d · Audio · Tray · Self-Updater"]
    LAUNCHER["thk-launcher\nVanilla + 4 Mod Loaders · Model 3D Injector · CrashAnalyzer"]
    SERVER["thk-server\n10 Lõi Máy chủ · Telemetry CPU/TPS/Ping · FTP/FTPS Deploy"]
    MODS["thk-mods\n5 Kho Nội dung · Git Modpack · Server Pack Builder · Tối ưu FPS"]
    NETWORK["thk-network\nPhòng Online iroh · Đồng bộ Mod FTP · LAN/UPnP/IPv6 · Bore · Ping"]
    AUTH["thk-auth\nMicrosoft OAuth2 · Mojang Skin API · OS Keyring · Local Yggdrasil"]
    JAVA["thk-java\nGraalVM · Mojang JRE · Adoptium · Azul Zulu · OpenJDK Android"]
    RENDERER["thk-renderer3d\nwgpu 30 WGSL · Skin 2 lớp · Cape/Elytra · Custom 3D Model"]
    CORE["thk-core\nSafePath · SQLite WAL · DownloadManager Range/ETag · Bedrock Controls"]
    FFI["thk-android-ffi\nCầu nối JNI/Bionic thuần Rust · :game JVM · Overlay Engine"]

    APP --> LAUNCHER & SERVER & MODS & NETWORK & AUTH & JAVA & RENDERER & CORE
    LAUNCHER --> AUTH & JAVA & MODS & CORE
    SERVER --> JAVA & NETWORK & CORE
    MODS & NETWORK & AUTH & JAVA & RENDERER --> CORE
    FFI -.-> CORE
```

```text
trihienkun-laucher/
├── Cargo.toml                  # Cấu hình Cargo Workspace (10 crates, Rust 2021)
├── android/                    # Vỏ Android Activity/Service mỏng (.java) & tài nguyên đóng gói APK
├── assets/                     # 109 tài sản giao diện RPG 9-slice, 8 cảnh Minecraft RPG 4K & biểu tượng 3D, ngôn ngữ vi/en
├── scripts/                    # Kịch bản đóng gói APK arm64-v8a căn chỉnh 16 KB
├── crates/
│   ├── thk-core/               # Mô hình miền, SafePath, SQLite WAL, DownloadManager, nén/giải nén, i18n
│   ├── thk-auth/               # Microsoft OAuth2 (3 luồng), Mojang Skin/Cape API, Keyring, Local Yggdrasil
│   ├── thk-java/               # Quét & cài tự động GraalVM, Mojang JRE, Adoptium, Zulu, OpenJDK ARM64
│   ├── thk-mods/               # 5 kho nội dung, cài đặt theo giao dịch, Git Modpack & đề xuất tối ưu
│   ├── thk-launcher/           # Khởi chạy Vanilla + 4 Loaders, nhúng Model 3D, Mobile JVM & CrashAnalyzer
│   ├── thk-server/             # 10 lõi máy chủ, giám sát tài nguyên/TPS/Ping, phân quyền & FTP/FTPS
│   ├── thk-network/            # Phòng Online iroh, Đồng bộ Mod FTP 1 Key, LAN/UPnP/IPv6, Bore & Discord RPC
│   ├── thk-renderer3d/         # Bộ kết xuất wgpu 3D: Nhân vật, Cape, Elytra & Custom Model (CPM/Figura/YSM)
│   ├── thk-android-ffi/        # Thư viện cdylib JNI/Bionic thuần Rust cho Android (0 C/C++)
│   └── thk-app/                # Ứng dụng Desktop & Android, UI đáp ứng, Phím Bedrock & Self-Updater
└── docs/                       # Tài liệu kiến trúc, bảo mật, hướng dẫn sử dụng & bộ ảnh giao diện
```

---

<a id="tu-bien-dich"></a>

## Tự biên dịch & Kiểm thử

### Yêu cầu thư viện hệ thống trên Debian / Ubuntu

```bash
sudo apt-get update
sudo apt-get install -y pkg-config libasound2-dev libgtk-3-dev libayatana-appindicator3-dev \
  libxdo-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev
```

### Kiểm định chất lượng & Biên dịch từ mã nguồn

```bash
# Kiểm tra định dạng, phân tích tĩnh (0 cảnh báo) & chạy toàn bộ kiểm thử
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace -- --test-threads=1

# Biên dịch bản phát hành Desktop (Windows / Linux / macOS)
cargo build --release -p thk-app

# Đóng gói bản phát hành Android ARM64 APK (yêu cầu Android SDK & NDK)
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-android-apk.ps1 -Profile release
```

---

<a id="thu-muc-du-lieu"></a>

## Thư mục dữ liệu

| Nền tảng | Đường dẫn mặc định |
| :--- | :--- |
| **Windows** | `%APPDATA%\.TriHienKunLaucher` |
| **Linux** | `~/.config/.TriHienKunLaucher` |
| **macOS** | `~/Library/Application Support/.TriHienKunLaucher` |
| **Android** | `/data/user/0/com.trihienkun.laucher/files/.TriHienKunLaucher` |

> Bạn có thể trỏ sang thư mục dữ liệu độc lập bằng biến môi trường `THK_DATA_DIR`.

---

<a id="tai-lieu"></a>

## Tài liệu

| Tài liệu | Nội dung |
| :--- | :--- |
| [Hướng dẫn sử dụng](docs/USER_GUIDE.md) | Chi tiết từng phân hệ, quản trị máy chủ, Phòng Online, Đồng bộ FTP & cài đặt Android |
| [Kiến trúc hệ thống](docs/ARCHITECTURE.md) | Sơ đồ phụ thuộc 10 crates, giao dịch cài gói, luồng bất đồng bộ & cơ chế tự cập nhật |
| [Cơ sở dữ liệu & Lưu trữ khóa](docs/DATABASE_SCHEMA.md) | Cấu trúc bảng SQLite `WAL` và cách bảo vệ token/mật khẩu |
| [Mô hình bảo mật](docs/SECURITY.md) | `SafePath`, kiểm chứng `SHA-256`, cô lập FFI và phân tách khóa truy cập |
| [Kiểm thử & Trạng thái xác minh](docs/TESTING.md) | Danh mục kiểm thử đơn vị, regression giao diện và phạm vi xác minh |
| [Hướng dẫn đóng góp](CONTRIBUTING.md) | Quy ước mã nguồn, kiểm tra trước khi gửi Pull Request |

---

## Giấy phép

Phát hành theo giấy phép [**MIT**](LICENSE). Bản quyền © 2026 **TriHienKun**.
