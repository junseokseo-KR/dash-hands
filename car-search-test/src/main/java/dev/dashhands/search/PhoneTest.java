package dev.dashhands.search;

import android.app.Activity;
import android.app.SearchManager;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.provider.MediaStore;
import android.widget.*;

public final class PhoneTest extends Activity {
    private LinearLayout page;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setGravity(android.view.Gravity.CENTER);
        setContentView(page);
        Uri destination = Uri.parse("nmap://navigation").buildUpon()
            .appendQueryParameter("dlat", "37.4979502")
            .appendQueryParameter("dlng", "127.0276368")
            .appendQueryParameter("dname", "강남역")
            .appendQueryParameter("appname", getPackageName()).build();
        add("네이버지도 강남역 안내 요청", new Intent(Intent.ACTION_VIEW, destination)
            .setPackage("com.nhn.android.nmap"));
        add("YouTube Music 아이유 좋은 날 재생 요청", new Intent(MediaStore.INTENT_ACTION_MEDIA_PLAY_FROM_SEARCH)
            .setPackage("com.google.android.apps.youtube.music")
            .putExtra(MediaStore.EXTRA_MEDIA_FOCUS, "vnd.android.cursor.item/audio")
            .putExtra(MediaStore.EXTRA_MEDIA_ARTIST,"아이유")
            .putExtra(MediaStore.EXTRA_MEDIA_TITLE,"좋은 날")
            .putExtra(SearchManager.QUERY,"아이유 좋은 날"));
    }

    private void add(String label, Intent request) {
        Button b = new Button(this);
        b.setText(label);
        b.setOnClickListener(v -> {
            try { startActivity(request); }
            catch (android.content.ActivityNotFoundException e) {
                Toast.makeText(this,"실행할 앱 없음",Toast.LENGTH_SHORT).show();
            }
        });
        page.addView(b);
    }
}