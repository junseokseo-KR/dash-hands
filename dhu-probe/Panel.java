package dev.dashhands.dhutest;

import android.app.*;
import android.content.Intent;
import android.graphics.SurfaceTexture;
import android.hardware.display.*;
import android.os.Bundle;
import android.view.*;
import android.widget.*;
import android.util.Log;
import android.accessibilityservice.AccessibilityService.GestureResultCallback;
import android.accessibilityservice.GestureDescription;

public final class Panel extends Activity implements TextureView.SurfaceTextureListener {
    static final int W=800, H=480;
    private VirtualDisplay screen;
    private Surface surface;
    private TextView status;
    private TextureView preview;
    private int frames;

    void report(String line) {
        status.append(line+"\n");
        Log.i("HandsPanel",line);
    }
    void button(LinearLayout row,String name,Runnable action) {
        Button b=new Button(this);
        b.setText(name);
        b.setOnClickListener(v -> action.run());
        row.addView(b,new LinearLayout.LayoutParams(0,-2,1));
    }
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        ScrollView scroll=new ScrollView(this);
        LinearLayout page=new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(36,120,36,120);
        scroll.addView(page);
        setContentView(scroll);
        TextView title=new TextView(this);
        title.setText("Hands  /  자체 화면 실험\n미리보기를 누르면 해당 가상 화면에만 터치를 요청합니다. 정차 중에 사용하세요.");
        page.addView(title);
        preview=new TextureView(this);
        page.addView(preview,-1,Math.max(240,(getResources().getDisplayMetrics().widthPixels-72)*H/W));
        preview.setSurfaceTextureListener(this);
        preview.setOnTouchListener((v,e)->{
            if (e.getAction()==MotionEvent.ACTION_UP && screen!=null) {
                int x=(int)(e.getX()*W/v.getWidth()), y=(int)(e.getY()*H/v.getHeight());
                if (x>=0 && y>=0 && x<W && y<H) tap(x,y);
            }
            return true;
        });
        LinearLayout apps=new LinearLayout(this);
        page.addView(apps);
        button(apps,"계산기",()->launch("com.sec.android.app.popupcalculator"));
        button(apps,"네이버지도",()->launch("com.nhn.android.nmap"));
        button(apps,"YT Music",()->launch("com.google.android.apps.youtube.music"));
        LinearLayout actions=new LinearLayout(this);
        page.addView(actions);
        button(actions,"비공개 화면",()->create(false));
        button(actions,"공개 화면",()->create(true));
        button(actions,"종료",this::finish);
        status=new TextView(this);
        page.addView(status);
    }
    void tap(int x,int y) {
        if (Probe.active==null) { report("터치하려면 테스트 앱의 접근성 서비스를 켜세요."); return; }
        int id=screen.getDisplay().getDisplayId();
        try {
            if (!Probe.active.tap(id,x,y,new GestureResultCallback() {
                @Override public void onCompleted(GestureDescription g) { report("터치 전송 완료"); }
                @Override public void onCancelled(GestureDescription g) { report("터치 취소"); }
            })) report("터치 거절");
        } catch (RuntimeException e) { report("터치 오류 "+e.getClass().getSimpleName()); }
    }
    void launch(String pkg) {
        if (screen==null) return;
        Intent intent=pkg==null ? new Intent(this,Target.class) : getPackageManager().getLaunchIntentForPackage(pkg);
        if (intent==null) { report(pkg+" 실행 항목 없음"); return; }
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK);
        int id=screen.getDisplay().getDisplayId();
        if (id<=0) return;
        try {
            if (!getSystemService(ActivityManager.class).isActivityStartAllowedOnDisplay(this,id,intent)) {
                report((pkg==null?"자체 앱":pkg)+" 외부 화면 실행 불허"); return;
            }
            startActivity(intent,ActivityOptions.makeBasic().setLaunchDisplayId(id).toBundle());
            report((pkg==null?"자체 앱":pkg)+" 실행 요청, 미리보기에서 확인");
        } catch (RuntimeException e) { report("실행 거부 "+e.getClass().getSimpleName()); }
    }
    void create(boolean shared) {
        if (surface==null) return;
        release();
        frames=0;
        int flags=DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY | DisplayManager.VIRTUAL_DISPLAY_FLAG_PRESENTATION;
        if (shared) flags|=DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC;
        try {
            screen=getSystemService(DisplayManager.class).createVirtualDisplay("Hands Lab",W,H,160,surface,flags);
            if (screen==null) { report("화면 생성 실패"); return; }
            report((shared?"공개":"비공개")+" 화면 "+screen.getDisplay().getDisplayId());
            launch(null);
        } catch (RuntimeException e) { report("화면 생성 거부 "+e.getClass().getSimpleName()); }
    }
    void release() {
        if (screen!=null) {screen.release(); screen=null;}
    }
    @Override public void onSurfaceTextureAvailable(SurfaceTexture t,int w,int h) {
        t.setDefaultBufferSize(W,H);
        surface=new Surface(t);
        create(false);
    }
    @Override public void onSurfaceTextureUpdated(SurfaceTexture t) {
        if (++frames==1) report("화면 프레임 수신");
    }
    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture t,int w,int h) { t.setDefaultBufferSize(W,H); }
    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture t) {
        release();
        if (surface!=null) surface.release();
        surface=null;
        return true;
    }
    @Override protected void onDestroy() { release(); super.onDestroy(); }

    public static final class Target extends Activity {
        int count;
        @Override public void onCreate(Bundle saved) {
            super.onCreate(saved);
            if (getDisplay().getDisplayId()<=0) { finish(); return; }
            Button b=new Button(this);
            b.setText("Hands  /  여기를 눌러 입력 확인");
            b.setOnClickListener(v -> {
                b.setText("입력 확인 "+(++count));
                Log.i("HandsPanel","Target clicked on "+getDisplay().getDisplayId());
            });
            setContentView(b);
        }
    }
}