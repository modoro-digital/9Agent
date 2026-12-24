# 9Agent

Trình duyệt AI cho macOS và Windows, viết bằng Rust. Người dùng giao mục tiêu bằng lời; 9Agent lập kế hoạch, thao tác trên nhiều trang web và ứng dụng, rồi trả kết quả.

> **Trạng thái:** mới khởi tạo. Repo chưa có mã nguồn và chưa có bản cài đặt. Các tính năng dưới đây là mục tiêu thiết kế, chưa hoạt động.

## Tính năng dự kiến

- **Deep Action:** chia mục tiêu thành từng bước rồi thực hiện trên web và ứng dụng, như bấm nút, điền biểu mẫu, đặt lịch, đăng bài. Tác vụ có thể chạy trong cửa sổ riêng.
- **Deep Search:** thu thập thông tin từ trang công khai và tài khoản người dùng đã đăng nhập (X, Reddit, email, CRM), rồi tổng hợp thành báo cáo.
- **Bộ nhớ cục bộ:** mặc định lưu dữ liệu trên máy người dùng và mã hóa thông tin đăng nhập.

## Trường hợp sử dụng

- Nghiên cứu thị trường, nhà đầu tư và đối thủ
- Thu thập đánh giá, phản hồi hoặc gửi biểu mẫu trên nhiều trang
- Lên lịch trình chuyến đi, chuẩn bị hồ sơ ứng tuyển và các quy trình lặp lại trên nhiều tab

## Giới hạn cần biết

Agent điều khiển trình duyệt có thể thao tác sai trên giao diện phức tạp, lặp bước hoặc dừng ở CAPTCHA. Nội dung trang web độc hại cũng có thể tìm cách điều khiển agent (prompt injection). Hãy giám sát khi agent chạy, nhất là trước các bước gửi, đăng hoặc thanh toán.

## Phát triển

Dự án dùng [Rust](https://www.rust-lang.org/tools/install) và Cargo. Hướng dẫn build sẽ được bổ sung cùng mã nguồn đầu tiên.

## Giấy phép

Phát hành theo [giấy phép MIT](LICENSE).
