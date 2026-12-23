package dev.dashhands.dhutest;

import android.accessibilityservice.AccessibilityService.*;
import android.accessibilityservice.GestureDescription;
import android.app.*;
import android.content.Intent;
import android.graphics.Bitmap;
import android.hardware.display.DisplayManager;
import android.os.Bundle;
import android.provider.Settings;
import android.util.Log;
import android.view.*;
import android.widget.*;
import java.util.TreeSet;

public class Main extends Activity {
    LinearLayout page;
    TextView status;
    EditText target;
    ImageView preview;

    void button(String label, Runnable action) {
        Button b = new Button(this);
        b.setText(label);
        b.setOnClickListener(v -> action.run());
        page.addView(b);
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        ScrollView scroll = new ScrollView(this);
        page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(36,110,36,120);
        scroll.addView(page);
        setContentView(scroll);
        TextView info = new TextView(this);
        info.setText("Hands  /  DHU 테스트\n접근성 권한으로 지정한 외부 화면만 시험합니다. 이미지를 저장하거나 전송하지 않습니다. 시험 후 서비스를 꺼 주세요.");
        page.addView(info);
        button("자체 가상 화면 시험", () -> startActivity(new Intent(this, Panel.class)));
        button("접근성 설정 열기", () -> startActivity(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)));
        button("화면 목록 갱신", this::scan);
        status = new TextView(this);
        page.addView(status);
        target = new EditText(this);
        target.setHint("외부 화면 ID");
        target.setInputType(2);
        int id = getIntent().getIntExtra("display_id", -1);
        if (id > 0) target.setText(String.valueOf(id));
        page.addView(target);
        button("한 번 캡처", this::capture);
        if (android.os.Build.VERSION.SDK_INT >= 34)
            button("외부 접근성 창 캡처", this::windowCapture);
        button("좌표로 터치 시험", this::manual);
        preview = new ImageView(this);
        preview.setAdjustViewBounds(true);
        page.addView(preview);
        button("서비스 끄기", () -> { if (Probe.active != null) Probe.active.disableSelf(); });
    }

    void report(String message) {
        status.append(message + "\n");
        Log.i("HandsDhu", message);
    }

    @Override protected void onResume() { super.onResume(); scan(); }
    @Override protected void onPause() { super.onPause(); preview.setImageDrawable(null); }

    void scan() {
        status.setText("");
        TreeSet<Integer> ids = new TreeSet<>();
        for (Display display : getSystemService(DisplayManager.class).getDisplays())
            ids.add(display.getDisplayId());
        report("일반 앱 화면 " + ids);
        Probe service = Probe.active;
        if (service == null) { report("접근성 서비스 꺼짐"); return; }
        ids.clear();
        var windows = service.getWindowsOnAllDisplays();
        for (int i=0; i<windows.size(); i++) ids.add(windows.keyAt(i));
        report("접근성 창이 있는 화면 " + ids);
    }

    void capture() {
        scan();
        preview.setImageDrawable(null);
        Probe service = Probe.active;
        if (service == null) return;
        int id = 0;
        try { id = Integer.parseInt(target.getText().toString()); }
        catch (NumberFormatException ignored) {}
        if (id <= 0) { report("외부 화면 번호를 입력하세요."); return; }
        request(service, id, -1);
    }

    void manual() {
        if (Probe.active == null) { scan(); return; }
        EditText input = new EditText(this);
        input.setHint("x,y");
        new AlertDialog.Builder(this).setTitle("외부 화면 좌표").setView(input)
            .setNegativeButton("취소", null).setPositiveButton("확인", (d,w) -> {
                try {
                    int id = Integer.parseInt(target.getText().toString());
                    String[] parts = input.getText().toString().split(",");
                    if (id <= 0 || parts.length != 2) throw new NumberFormatException();
                    int x = Integer.parseInt(parts[0].trim()), y = Integer.parseInt(parts[1].trim());
                    if (x < 0 || y < 0) throw new NumberFormatException();
                    confirm(id,x,y);
                } catch (NumberFormatException e) { report("양수 화면 ID와 좌표 x,y를 확인하세요."); }
            }).show();
    }

    void windowCapture() {
        scan();
        preview.setImageDrawable(null);
        Probe service = Probe.active;
        if (service == null) return;
        var groups = service.getWindowsOnAllDisplays();
        java.util.ArrayList<android.view.accessibility.AccessibilityWindowInfo> list = new java.util.ArrayList<>();
        for (int i=0; i<groups.size(); i++)
            if (groups.keyAt(i)>0) list.addAll(groups.valueAt(i));
        if (list.isEmpty()) { report("외부 접근성 창 없음"); return; }
        String[] labels = new String[list.size()];
        for(int i=0; i<labels.length; i++)
            labels[i]="화면 " + list.get(i).getDisplayId() + " / 창 " + list.get(i).getId();
        new AlertDialog.Builder(this).setTitle("캡처할 창").setItems(labels,(d,i) -> {
            var window = list.get(i);
            request(service, window.getDisplayId(), window.getId());
        }).show();
    }

    void request(Probe service, int id, int window) {
        try {
            report("화면 " + id + " / 창 " + window); TakeScreenshotCallback callback = new TakeScreenshotCallback() {
                public void onFailure(int error) { report("ID " + id + " 캡처 오류 " + error); }
                public void onSuccess(ScreenshotResult result) {
                    try (var buffer = result.getHardwareBuffer()) {
                        if (isFinishing() || isDestroyed()) return;
                        Bitmap b = Bitmap.wrapHardwareBuffer(buffer, result.getColorSpace());
                        if (b == null) { report("이미지 변환 실패"); return; }
                        report("ID " + id + " 캡처 " + b.getWidth() + " x " + b.getHeight() + " / 미리보기에서 터치할 지점 선택");
                        preview.setImageBitmap(b);
                        preview.setOnTouchListener((v,e) -> {
                            if (e.getAction() == MotionEvent.ACTION_UP) {
                                android.graphics.Matrix inverse = new android.graphics.Matrix();
                                if (!preview.getImageMatrix().invert(inverse)) return true;
                                float[] point = {e.getX(), e.getY()};
                                inverse.mapPoints(point);
                                if (point[0]>=0 && point[1]>=0 && point[0]<b.getWidth() && point[1]<b.getHeight())
                                    confirm(id,(int)point[0],(int)point[1]);
                            }
                            return true;
                        });
                    }
                }
            };
            if (window >= 0) service.takeScreenshotOfWindow(window, getMainExecutor(), callback);
            else service.takeScreenshot(id, getMainExecutor(), callback);
        } catch (RuntimeException ex) { report(ex.getClass().getSimpleName()); }
    }

    void confirm(int id, int x, int y) {
        new AlertDialog.Builder(this).setMessage("화면 " + id + "의 (" + x + ", " + y + ")를 한 번 누를까요?")
            .setNegativeButton("취소",null).setPositiveButton("터치",(dialog,which) -> {
                if (Probe.active == null) return;
                try {
                    boolean sent = Probe.active.tap(id,x,y,new GestureResultCallback() {
                        public void onCompleted(GestureDescription g) { report("전송 완료. DHU에서 반응을 확인하세요."); }
                        public void onCancelled(GestureDescription g) { report("전송 취소"); }
                    });
                    if (!sent) report("전송 거부");
                } catch (RuntimeException ex) { report(ex.getClass().getSimpleName()); }
            }).show();
    }
}
