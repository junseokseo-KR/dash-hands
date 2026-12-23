# Hands Search

Android Auto의 기본 내비게이션 앱에 강남역 검색을 요청하는 독립적인 POI 테스트 앱이다.
기존 Hands와 별도 패키지(dev.dashhands.search)로 설치된다. 접근성 서비스와 Shizuku를 호출하지 않는다.

## 재현

1. JDK 17 이상, Android SDK 37, Gradle 9.6.1 환경에서 저장소 루트에서 `gradle -p car-search-test assembleDebug`를 실행한다.
2. `car-search-test/build/outputs/apk/debug/car-search-test-debug.apk`를 테스트 폰에 설치한다.
3. Android Auto DHU를 연결하고 네이버지도를 마지막으로 사용한 내비게이션 앱으로 둔다.
4. 차량 앱 목록에서 Hands Search를 열고 강남역 검색을 한 번 선택한다.
5. 네이버지도가 강남역 주변을 보여 주는지 확인한다. 앱 로그의 Search request sent는 요청이 반환됐다는 의미만 갖는다.

## 2026-12-22 관찰

Android 17(API 37), SM-S916N, 네이버지도 6.14.0.12, 무선 ADB 터널로 연결한 DHU에서 확인했다.
폰의 일반 VIEW + geo 검색은 폰에서 결과 목록을 열었다. 차량에서는 CarContext.startCarApp과 ACTION_NAVIGATE,
geo:0,0?q=강남역 조합으로 지도에 검색 결과 핀이 표시됐다. 목적지 확정과 길 안내 시작은 시험하지 않았다.
검색어는 고정값이며 음성 인식이나 AI 연동은 포함하지 않는다.

실차에서 이 유형의 앱을 시험하려면 신뢰할 수 있는 배포 경로가 필요하다.
https://developer.android.com/training/cars/testing

## 폰에서 안내 및 재생 요청

스마트폰 앱 목록에서 Hands Search를 열면 네이버지도 강남역 안내 요청과 YouTube Music 아이유 좋은 날 재생 요청을 각각 실행할 수 있다. 폰에서 시작하는 시험이며 차량 앱의 장소 검색 버튼과 구분된다. 버튼을 누르면 실제 길 안내나 음악 재생이 시작될 수 있다. 앱 실행만으로는 요청을 전송하지 않는다.
