package dev.dashhands.search;

import android.content.Intent;
import android.net.Uri;
import android.util.Log;
import androidx.car.app.*;
import androidx.car.app.model.*;
import androidx.car.app.validation.HostValidator;

public final class SearchService extends CarAppService {
    @Override public HostValidator createHostValidator() {
        return new HostValidator.Builder(this).addAllowedHosts(androidx.car.app.R.array.hosts_allowlist_sample).build();
    }

    @Override public Session onCreateSession(SessionInfo info) {
        return new Session() {
            @Override public Screen onCreateScreen(Intent intent) {
                Log.i("HandsSearch", "Car screen opened");
                return new Screen(getCarContext()) {
                    @Override public Template onGetTemplate() {
                        Action search = new Action.Builder().setTitle("강남역 검색").setOnClickListener(() -> {
                            try {
                                getCarContext().startCarApp(new Intent(CarContext.ACTION_NAVIGATE,
                                    Uri.parse("geo:0,0?q=" + Uri.encode("강남역"))));
                                Log.i("HandsSearch", "Search request sent");
                            } catch (RuntimeException ex) {
                                Log.w("HandsSearch", "Search failed", ex);
                                CarToast.makeText(getCarContext(), "검색 요청 실패", CarToast.LENGTH_LONG).show();
                            }
                        }).build();
                        return new MessageTemplate.Builder("차량의 기본 내비게이션 앱에 강남역 검색을 요청합니다.")
                            .setTitle("Hands Search").setHeaderAction(Action.APP_ICON).addAction(search).build();
                    }
                };
            }
        };
    }
}
