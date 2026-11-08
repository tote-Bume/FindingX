package com.findingx.xt;

import android.app.Activity;
import android.graphics.Color;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.KeyEvent;
import android.view.View;
import android.view.animation.DecelerateInterpolator;
import android.webkit.JavascriptInterface;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

import java.io.BufferedReader;
import java.io.InputStreamReader;

/**
 * Finding XT 外壳：加载资产里的 TypeScript 前端，
 * 通过 AndroidBridge 把命令交给 su 执行（后端仍是模块的 webui.sh）。
 */
public class MainActivity extends Activity {

    private WebView web;
    private View splash;
    private View logo;
    private View halo;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_main);

        web = findViewById(R.id.web);
        splash = findViewById(R.id.splash);
        logo = findViewById(R.id.logo);
        halo = findViewById(R.id.halo);

        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(true);
        s.setAllowContentAccess(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setSupportZoom(false);
        s.setBuiltInZoomControls(false);
        web.setBackgroundColor(Color.parseColor("#121218"));
        web.setOverScrollMode(View.OVER_SCROLL_NEVER);
        web.addJavascriptInterface(new Bridge(), "AndroidBridge");
        web.setWebViewClient(new WebViewClient());
        web.loadUrl("file:///android_asset/index.html");

        playIntro();
    }

    /** 启动动画：logo 从静止微缩淡入，环缓慢扩张，然后整层淡出交给 WebView */
    private void playIntro() {
        logo.setAlpha(0f);
        logo.setScaleX(0.86f);
        logo.setScaleY(0.86f);
        logo.animate()
                .alpha(1f).scaleX(1f).scaleY(1f)
                .setDuration(560)
                .setInterpolator(new DecelerateInterpolator(1.6f))
                .start();

        halo.setAlpha(0f);
        halo.setScaleX(0.7f);
        halo.setScaleY(0.7f);
        halo.animate()
                .alpha(1f).scaleX(1.18f).scaleY(1.18f)
                .setDuration(900)
                .setInterpolator(new DecelerateInterpolator(1.2f))
                .start();

        Handler ui = new Handler(Looper.getMainLooper());
        ui.postDelayed(() -> {
            splash.animate()
                    .alpha(0f)
                    .setDuration(340)
                    .withEndAction(() -> splash.setVisibility(View.GONE))
                    .start();
            web.setAlpha(0f);
            web.animate().alpha(1f).setDuration(340).start();
        }, 1050);
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (keyCode == KeyEvent.KEYCODE_BACK && web != null && web.canGoBack()) {
            web.goBack();
            return true;
        }
        return super.onKeyDown(keyCode, event);
    }

    private class Bridge {
        @JavascriptInterface
        public void execAsync(String cmd, String id) {
            new Thread(() -> {
                String payload;
                try {
                    Process p = new ProcessBuilder("su", "-c", cmd)
                            .redirectErrorStream(true)
                            .start();
                    BufferedReader r = new BufferedReader(new InputStreamReader(p.getInputStream()));
                    StringBuilder sb = new StringBuilder();
                    String line;
                    while ((line = r.readLine()) != null) {
                        sb.append(line).append('\n');
                    }
                    p.waitFor();
                    payload = "{\"errno\":0,\"stdout\":\"" + esc(sb.toString()) + "\",\"stderr\":\"\"}";
                } catch (Exception ex) {
                    payload = "{\"errno\":1,\"stdout\":\"\",\"stderr\":\"" + esc(String.valueOf(ex)) + "\"}";
                }
                final String data = payload;
                runOnUiThread(() -> {
                    if (web != null) {
                        web.evaluateJavascript(
                                "window.__fxExecCb && window.__fxExecCb("
                                        + quote(id) + "," + data + ")", null);
                    }
                });
            }).start();
        }
    }

    private static String esc(String s) {
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '\\': b.append("\\\\"); break;
                case '"': b.append("\\\""); break;
                case '\n': b.append("\\n"); break;
                case '\r': b.append("\\r"); break;
                case '\t': b.append("\\t"); break;
                default:
                    if (c < 0x20) {
                        b.append(String.format("\\u%04x", (int) c));
                    } else {
                        b.append(c);
                    }
            }
        }
        return b.toString();
    }

    private static String quote(String s) {
        return "\"" + esc(s) + "\"";
    }
}
