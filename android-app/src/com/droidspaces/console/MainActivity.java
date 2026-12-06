package com.droidspaces.console;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.DownloadManager;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.webkit.CookieManager;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;
import android.widget.Toast;

import java.util.HashMap;
import java.util.Map;

public class MainActivity extends Activity {
    private static final int REQ_FILE_CHOOSER = 1001;
    private static final int REQ_NOTIF_PERM = 1002;
    private static final String BASE_URL = "http://127.0.0.1:" + ConsoleService.PORT;

    private FrameLayout rootLayout;
    private WebView webView;
    private LinearLayout bootOverlay;
    private ProgressBar progressBar;
    private TextView statusText;
    private TextView detailText;
    private Button retryButton;

    private ValueCallback<Uri[]> fileUploadCallback;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private boolean pageLoaded = false;
    private int pollAttempts = 0;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        requestNotificationPermissionIfNeeded();
        buildUi();
        startDaemonAndWait(false);
    }

    private void requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= 33) {
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, REQ_NOTIF_PERM);
            }
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private void buildUi() {
        rootLayout = new FrameLayout(this);
        rootLayout.setBackgroundColor(Color.parseColor("#090D16"));

        // Handle Android 15/16 edge-to-edge system bars and soft keyboard insets cleanly
        if (Build.VERSION.SDK_INT >= 30) {
            rootLayout.setOnApplyWindowInsetsListener((v, insets) -> {
                android.graphics.Insets sys = insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.ime() | WindowInsets.Type.displayCutout()
                );
                v.setPadding(sys.left, sys.top, sys.right, sys.bottom);
                return WindowInsets.CONSUMED;
            });
        } else {
            rootLayout.setFitsSystemWindows(true);
        }

        webView = new WebView(this);
        webView.setBackgroundColor(Color.parseColor("#090D16"));
        WebSettings settings = webView.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setDatabaseEnabled(true);
        settings.setAllowFileAccess(true);
        settings.setUseWideViewPort(true);
        settings.setLoadWithOverviewMode(true);
        settings.setSupportZoom(false);
        settings.setBuiltInZoomControls(false);
        settings.setMediaPlaybackRequiresUserGesture(false);

        CookieManager.getInstance().setAcceptCookie(true);
        CookieManager.getInstance().setAcceptThirdPartyCookies(webView, true);

        webView.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                Uri uri = request.getUrl();
                String host = uri.getHost();
                if (host != null && ("127.0.0.1".equals(host) || "localhost".equals(host))) {
                    return false;
                }
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, uri));
                } catch (Exception ignored) {
                }
                return true;
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                super.onPageFinished(view, url);
                CookieManager.getInstance().flush();
                if (url != null && url.startsWith(BASE_URL)) {
                    pageLoaded = true;
                    bootOverlay.setVisibility(View.GONE);
                }
            }

            @Override
            public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
                super.onReceivedError(view, request, error);
                if (request.isForMainFrame()) {
                    showError("无法连接本地引擎 (" + error.getDescription() + ")");
                }
            }
        });

        webView.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(
                    WebView view,
                    ValueCallback<Uri[]> filePathCallback,
                    FileChooserParams fileChooserParams
            ) {
                if (fileUploadCallback != null) {
                    fileUploadCallback.onReceiveValue(null);
                }
                fileUploadCallback = filePathCallback;

                Intent intent = new Intent(Intent.ACTION_GET_CONTENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                try {
                    startActivityForResult(Intent.createChooser(intent, "选择要上传到容器的文件"), REQ_FILE_CHOOSER);
                } catch (Exception e) {
                    fileUploadCallback = null;
                    Toast.makeText(MainActivity.this, "无法打开文件选择器", Toast.LENGTH_SHORT).show();
                    return false;
                }
                return true;
            }
        });

        webView.setDownloadListener((url, userAgent, contentDisposition, mimeType, contentLength) -> {
            try {
                DownloadManager.Request req = new DownloadManager.Request(Uri.parse(url));
                String cookie = CookieManager.getInstance().getCookie(url);
                if (cookie != null) {
                    req.addRequestHeader("Cookie", cookie);
                }
                if (userAgent != null) {
                    req.addRequestHeader("User-Agent", userAgent);
                }
                String fileName = URLUtil.guessFileName(url, contentDisposition, mimeType);
                req.setTitle(fileName);
                req.setDescription("正在从容器下载文件...");
                req.setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED);
                req.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, fileName);

                DownloadManager dm = (DownloadManager) getSystemService(DOWNLOAD_SERVICE);
                if (dm != null) {
                    dm.enqueue(req);
                    Toast.makeText(MainActivity.this, "已开始下载: " + fileName, Toast.LENGTH_SHORT).show();
                }
            } catch (Exception e) {
                Toast.makeText(MainActivity.this, "下载失败: " + e.getMessage(), Toast.LENGTH_LONG).show();
            }
        });

        rootLayout.addView(webView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        ));

        // Native dark boot / Root error overlay
        bootOverlay = new LinearLayout(this);
        bootOverlay.setOrientation(LinearLayout.VERTICAL);
        bootOverlay.setGravity(Gravity.CENTER);
        bootOverlay.setBackgroundColor(Color.parseColor("#090D16"));
        int pad = dp(28);
        bootOverlay.setPadding(pad, pad, pad, pad);

        TextView titleView = new TextView(this);
        titleView.setText("Droidspaces Console");
        titleView.setTextColor(Color.parseColor("#E6EDF7"));
        titleView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 22);
        titleView.setGravity(Gravity.CENTER);
        bootOverlay.addView(titleView);

        progressBar = new ProgressBar(this);
        LinearLayout.LayoutParams pbLp = new LinearLayout.LayoutParams(dp(36), dp(36));
        pbLp.topMargin = dp(20);
        bootOverlay.addView(progressBar, pbLp);

        statusText = new TextView(this);
        statusText.setText("正在启动本地 Root 引擎...");
        statusText.setTextColor(Color.parseColor("#38BDF8"));
        statusText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        statusText.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams stLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        stLp.topMargin = dp(14);
        bootOverlay.addView(statusText, stLp);

        detailText = new TextView(this);
        detailText.setText("首次启动会请求 KernelSU / Magisk Root 授权，用于访问 Droidspaces 容器。");
        detailText.setTextColor(Color.parseColor("#8B9BB4"));
        detailText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        detailText.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams dtLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        dtLp.topMargin = dp(10);
        bootOverlay.addView(detailText, dtLp);

        retryButton = new Button(this);
        retryButton.setText("重试启动并请求 Root 权限");
        retryButton.setTextColor(Color.parseColor("#06101C"));
        retryButton.setAllCaps(false);
        GradientDrawable btnBg = new GradientDrawable();
        btnBg.setColor(Color.parseColor("#38BDF8"));
        btnBg.setCornerRadius(dp(10));
        retryButton.setBackground(btnBg);
        retryButton.setPadding(dp(20), dp(10), dp(20), dp(10));
        retryButton.setVisibility(View.GONE);
        retryButton.setOnClickListener(v -> startDaemonAndWait(true));
        LinearLayout.LayoutParams btnLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        btnLp.topMargin = dp(22);
        bootOverlay.addView(retryButton, btnLp);

        rootLayout.addView(bootOverlay, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        ));

        setContentView(rootLayout);
    }

    private void startDaemonAndWait(boolean forceRestart) {
        pageLoaded = false;
        pollAttempts = 0;
        bootOverlay.setVisibility(View.VISIBLE);
        progressBar.setVisibility(View.VISIBLE);
        retryButton.setVisibility(View.GONE);
        statusText.setText("正在启动 Droidspaces Console 引擎...");
        detailText.setText("等待 Root 引擎就绪（默认监听 7681 端口，支持电脑浏览器直连）");

        Intent serviceIntent = new Intent(this, ConsoleService.class);
        serviceIntent.setAction(forceRestart ? ConsoleService.ACTION_RESTART : ConsoleService.ACTION_START);
        startForegroundService(serviceIntent);

        pollDaemonReady();
    }

    private void pollDaemonReady() {
        if (isFinishing() || isDestroyed()) return;
        if (ConsoleService.isRunning && ConsoleService.currentAppToken != null) {
            loadConsoleIntoWebView();
            return;
        }
        if (ConsoleService.lastError != null && !ConsoleService.isStarting) {
            showError(ConsoleService.lastError);
            return;
        }
        pollAttempts++;
        if (pollAttempts > 75) {
            showError("引擎启动超时。请检查 KernelSU / Magisk 是否已授予本应用 Root 权限。");
            return;
        }
        mainHandler.postDelayed(this::pollDaemonReady, 200);
    }

    private void loadConsoleIntoWebView() {
        String token = ConsoleService.currentAppToken;
        if (token != null && !token.isEmpty()) {
            Map<String, String> headers = new HashMap<>();
            headers.put("X-App-Token", token);
            webView.loadUrl(BASE_URL + "/api/auth/app-handshake", headers);
        } else {
            webView.loadUrl(BASE_URL + "/");
        }
    }

    private void showError(String message) {
        bootOverlay.setVisibility(View.VISIBLE);
        progressBar.setVisibility(View.GONE);
        retryButton.setVisibility(View.VISIBLE);
        statusText.setText("启动遇到问题");
        detailText.setText(message);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_FILE_CHOOSER && fileUploadCallback != null) {
            Uri[] results = null;
            if (resultCode == RESULT_OK && data != null) {
                ClipData clipData = data.getClipData();
                if (clipData != null && clipData.getItemCount() > 0) {
                    results = new Uri[clipData.getItemCount()];
                    for (int i = 0; i < clipData.getItemCount(); i++) {
                        results[i] = clipData.getItemAt(i).getUri();
                    }
                } else if (data.getData() != null) {
                    results = new Uri[]{data.getData()};
                }
            }
            fileUploadCallback.onReceiveValue(results);
            fileUploadCallback = null;
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (pageLoaded && webView.canGoBack()) {
            webView.goBack();
        } else {
            // Keep background foreground service and terminal sessions alive
            moveTaskToBack(true);
        }
    }

    @Override
    protected void onDestroy() {
        mainHandler.removeCallbacksAndMessages(null);
        if (webView != null) {
            webView.destroy();
        }
        super.onDestroy();
    }

    private int dp(int value) {
        return Math.round(TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, value, getResources().getDisplayMetrics()));
    }
}
