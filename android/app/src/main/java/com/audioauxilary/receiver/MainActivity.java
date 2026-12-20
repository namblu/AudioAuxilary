package com.audioauxilary.receiver;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.media.AudioManager;
import android.net.Uri;
import android.net.nsd.NsdManager;
import android.net.nsd.NsdServiceInfo;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.net.InetAddress;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;

/**
 * Audio Auxilary Android receiver.
 *
 * <p>The app discovers Audio Auxilary senders with mDNS ({@code _audioaux._tcp}),
 * then hosts the existing web receiver inside a WebView. A loopback relay maps
 * the PC's plain-HTTP server to {@code 127.0.0.1}, which keeps the WebView in a
 * secure context so Opus/WebCodecs and AudioWorklet stay available.</p>
 */
public class MainActivity extends Activity {

    private static final String TAG = "AudioAuxilary";
    private static final String SERVICE_TYPE = "_audioaux._tcp.";
    private static final int DEFAULT_PORT = 8765;
    private static final String PREFS = "audio_auxilary";
    private static final String PREF_LAST = "last_address";

    private static final int BG = Color.rgb(7, 11, 24);
    private static final int PANEL = Color.rgb(14, 23, 48);
    private static final int TEXT = Color.rgb(234, 240, 255);
    private static final int MUTED = Color.rgb(147, 161, 196);
    private static final int DIM = Color.rgb(105, 117, 146);
    private static final int ACCENT = Color.rgb(139, 107, 255);
    private static final int ACCENT_2 = Color.rgb(38, 220, 242);
    private static final int GREEN = Color.rgb(52, 211, 153);
    private static final int STROKE = 0x22FFFFFF;

    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final List<ServerEntry> servers = new ArrayList<>();
    private final ArrayDeque<NsdServiceInfo> resolveQueue = new ArrayDeque<>();

    private FrameLayout root;
    private ScrollView setupScroll;
    private LinearLayout serverList;
    private TextView statusView;
    private EditText addressInput;
    private LinearLayout webContainer;
    private FrameLayout webFrame;
    private LinearLayout loadingOverlay;
    private LinearLayout errorOverlay;
    private TextView errorText;
    private TextView pcTitle;
    private TextView pcSubtitle;
    private WebView webView;
    private LoopbackProxy proxy;

    private NsdManager nsdManager;
    private NsdManager.DiscoveryListener discoveryListener;
    private WifiManager.MulticastLock multicastLock;
    private boolean discovering;
    private boolean resolving;
    private volatile boolean connecting;

    private static final class ServerEntry {
        final String serviceName;
        final InetAddress host;
        final int port;

        ServerEntry(String serviceName, InetAddress host, int port) {
            this.serviceName = serviceName;
            this.host = host;
            this.port = port;
        }
    }


    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        configureWindow();
        setVolumeControlStream(AudioManager.STREAM_MUSIC);
        nsdManager = (NsdManager) getSystemService(Context.NSD_SERVICE);
        buildUi();
        applyInsets();
        root.requestApplyInsets();

        String last = prefs().getString(PREF_LAST, "");
        if (last != null && !last.isEmpty()) {
            addressInput.setText(last);
        }
        startDiscovery();
    }

    private SharedPreferences prefs() {
        return getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    private void configureWindow() {
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
    }

    @SuppressWarnings("deprecation")
    private void applyInsets() {
        root.setOnApplyWindowInsetsListener((view, insets) -> {
            int left;
            int top;
            int right;
            int bottom;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                android.graphics.Insets bars = insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                left = bars.left;
                top = bars.top;
                right = bars.right;
                bottom = bars.bottom;
                int ime = insets.getInsets(WindowInsets.Type.ime()).bottom;
                if (ime > bottom) bottom = ime;
            } else {
                left = insets.getSystemWindowInsetLeft();
                top = insets.getSystemWindowInsetTop();
                right = insets.getSystemWindowInsetRight();
                bottom = insets.getSystemWindowInsetBottom();
            }
            view.setPadding(left, top, right, bottom);
            return insets;
        });
    }

    /* ------------------------------------------------------------------ */
    /* UI construction                                                     */
    /* ------------------------------------------------------------------ */

    private void buildUi() {
        root = new FrameLayout(this);
        root.setBackgroundColor(BG);
        setContentView(root);

        setupScroll = new ScrollView(this);
        setupScroll.setFillViewport(true);
        setupScroll.setBackgroundColor(BG);
        setupScroll.setClipToPadding(false);

        LinearLayout setup = new LinearLayout(this);
        setup.setOrientation(LinearLayout.VERTICAL);
        setup.setPadding(dp(24), dp(28), dp(24), dp(32));
        setupScroll.addView(setup, new ScrollView.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        buildBrand(setup);
        addSpace(setup, 26);

        LinearLayout statusCard = new LinearLayout(this);
        statusCard.setOrientation(LinearLayout.HORIZONTAL);
        statusCard.setGravity(Gravity.CENTER_VERTICAL);
        statusCard.setPadding(dp(16), dp(14), dp(16), dp(14));
        statusCard.setBackground(rounded(PANEL, 16, STROKE, 1));

        View dot = new View(this);
        dot.setBackground(rounded(GREEN, 4, 0, 0));
        LinearLayout.LayoutParams dotParams = new LinearLayout.LayoutParams(dp(8), dp(8));
        dotParams.rightMargin = dp(10);
        statusCard.addView(dot, dotParams);

        statusView = text("Looking for your PC...", 13, MUTED, Typeface.NORMAL);
        statusCard.addView(statusView, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        setup.addView(statusCard, matchWidth());

        addSpace(setup, 26);
        buildNearbyHeader(setup);

        serverList = new LinearLayout(this);
        serverList.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams listParams = matchWidth();
        listParams.topMargin = dp(12);
        setup.addView(serverList, listParams);

        addSpace(setup, 22);
        buildDivider(setup, "OR CONNECT MANUALLY");
        addSpace(setup, 14);

        addressInput = new EditText(this);
        addressInput.setSingleLine(true);
        addressInput.setTextColor(TEXT);
        addressInput.setHintTextColor(DIM);
        addressInput.setHint("192.168.1.20:8765");
        addressInput.setTextSize(15);
        addressInput.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        addressInput.setImeOptions(EditorInfo.IME_ACTION_GO);
        addressInput.setPadding(dp(16), dp(14), dp(16), dp(14));
        addressInput.setBackground(rounded(PANEL, 16, STROKE, 1));
        addressInput.setOnEditorActionListener((v, actionId, event) -> {
            if (actionId == EditorInfo.IME_ACTION_GO) {
                connectManual();
                return true;
            }
            return false;
        });
        setup.addView(addressInput, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(52)));

        addSpace(setup, 10);
        TextView connectButton = primaryButton("Connect");
        connectButton.setOnClickListener(v -> connectManual());
        setup.addView(connectButton, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(52)));

        addSpace(setup, 16);
        TextView hint = text(
                "Run Audio Auxilary on your PC and keep both devices on the same Wi-Fi. "
                        + "The address and QR code are shown in the desktop app.",
                12, DIM, Typeface.NORMAL);
        hint.setLineSpacing(dp(4), 1f);
        setup.addView(hint, matchWidth());

        addSpace(setup, 30);
        TextView footer = text("Direct - local - no cloud     v0.1.0", 11, DIM, Typeface.NORMAL);
        footer.setGravity(Gravity.CENTER);
        setup.addView(footer, matchWidth());

        root.addView(setupScroll, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        buildWebContainer();
        root.addView(webContainer, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    private void buildBrand(LinearLayout parent) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);

        ImageView logo = new ImageView(this);
        logo.setImageResource(R.mipmap.ic_launcher);
        logo.setContentDescription("Audio Auxilary");
        row.addView(logo, new LinearLayout.LayoutParams(dp(58), dp(58)));

        LinearLayout textColumn = new LinearLayout(this);
        textColumn.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams textParams = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        textParams.leftMargin = dp(14);
        row.addView(textColumn, textParams);

        TextView title = text("Audio Auxilary", 25, TEXT, Typeface.BOLD);
        textColumn.addView(title);

        TextView subtitle = text("LAN AUDIO RECEIVER", 10, MUTED, Typeface.BOLD);
        subtitle.setLetterSpacing(0.16f);
        LinearLayout.LayoutParams subtitleParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        subtitleParams.topMargin = dp(2);
        textColumn.addView(subtitle, subtitleParams);

        parent.addView(row, matchWidth());
    }

    private void buildNearbyHeader(LinearLayout parent) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);

        TextView label = text("NEARBY PCS", 10, MUTED, Typeface.BOLD);
        label.setLetterSpacing(0.14f);
        row.addView(label, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView refresh = text("Refresh", 12, ACCENT_2, Typeface.BOLD);
        refresh.setPadding(dp(10), dp(6), dp(2), dp(6));
        refresh.setClickable(true);
        refresh.setFocusable(true);
        refresh.setOnClickListener(v -> {
            stopDiscovery();
            startDiscovery();
        });
        row.addView(refresh);

        parent.addView(row, matchWidth());
    }

    private void buildDivider(LinearLayout parent, String label) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);

        View left = new View(this);
        left.setBackgroundColor(STROKE);
        row.addView(left, new LinearLayout.LayoutParams(0, dp(1), 1f));

        TextView text = text(label, 9, DIM, Typeface.BOLD);
        text.setLetterSpacing(0.12f);
        text.setPadding(dp(12), 0, dp(12), 0);
        row.addView(text);

        View right = new View(this);
        right.setBackgroundColor(STROKE);
        row.addView(right, new LinearLayout.LayoutParams(0, dp(1), 1f));

        parent.addView(row, matchWidth());
    }

    private void buildWebContainer() {
        webContainer = new LinearLayout(this);
        webContainer.setOrientation(LinearLayout.VERTICAL);
        webContainer.setBackgroundColor(BG);
        webContainer.setVisibility(View.GONE);

        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setBackgroundColor(BG);
        bar.setPadding(dp(6), 0, dp(8), 0);

        TextView back = text("\u2039", 32, TEXT, Typeface.NORMAL);
        back.setGravity(Gravity.CENTER);
        back.setContentDescription("Back to PCs");
        back.setClickable(true);
        back.setFocusable(true);
        back.setOnClickListener(v -> disconnect());
        bar.addView(back, new LinearLayout.LayoutParams(dp(44), dp(52)));

        LinearLayout titles = new LinearLayout(this);
        titles.setOrientation(LinearLayout.VERTICAL);
        titles.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams titleParams = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        bar.addView(titles, titleParams);

        pcTitle = text("Audio Auxilary", 15, TEXT, Typeface.BOLD);
        pcTitle.setSingleLine(true);
        pcTitle.setEllipsize(android.text.TextUtils.TruncateAt.END);
        titles.addView(pcTitle);

        pcSubtitle = text("Direct local link", 11, MUTED, Typeface.NORMAL);
        pcSubtitle.setSingleLine(true);
        pcSubtitle.setEllipsize(android.text.TextUtils.TruncateAt.END);
        titles.addView(pcSubtitle);

        TextView change = text("Change PC", 12, ACCENT_2, Typeface.BOLD);
        change.setPadding(dp(10), dp(8), dp(10), dp(8));
        change.setClickable(true);
        change.setFocusable(true);
        change.setOnClickListener(v -> disconnect());
        bar.addView(change);

        webContainer.addView(bar, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(54)));

        View divider = new View(this);
        divider.setBackgroundColor(STROKE);
        webContainer.addView(divider, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(1)));

        webFrame = new FrameLayout(this);
        webFrame.setBackgroundColor(BG);
        LinearLayout.LayoutParams frameParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        webContainer.addView(webFrame, frameParams);

        loadingOverlay = new LinearLayout(this);
        loadingOverlay.setOrientation(LinearLayout.VERTICAL);
        loadingOverlay.setGravity(Gravity.CENTER);
        loadingOverlay.setBackgroundColor(BG);

        ProgressBar spinner = new ProgressBar(this);
        if (spinner.getIndeterminateDrawable() != null) {
            spinner.getIndeterminateDrawable().setTint(ACCENT_2);
        }
        loadingOverlay.addView(spinner, new LinearLayout.LayoutParams(dp(42), dp(42)));

        TextView connectingText = text("Connecting to your PC...", 14, MUTED, Typeface.NORMAL);
        LinearLayout.LayoutParams connectingParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        connectingParams.topMargin = dp(16);
        loadingOverlay.addView(connectingText, connectingParams);
        webFrame.addView(loadingOverlay, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        errorOverlay = new LinearLayout(this);
        errorOverlay.setOrientation(LinearLayout.VERTICAL);
        errorOverlay.setGravity(Gravity.CENTER_HORIZONTAL);
        errorOverlay.setBackgroundColor(BG);
        errorOverlay.setPadding(dp(32), dp(32), dp(32), dp(32));
        errorOverlay.setVisibility(View.GONE);

        TextView errorTitle = text("Can't reach your PC", 23, TEXT, Typeface.BOLD);
        errorTitle.setGravity(Gravity.CENTER);
        errorOverlay.addView(errorTitle);

        errorText = text("", 13, MUTED, Typeface.NORMAL);
        errorText.setGravity(Gravity.CENTER);
        errorText.setMaxWidth(dp(320));
        errorText.setLineSpacing(dp(3), 1f);
        LinearLayout.LayoutParams errorParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        errorParams.topMargin = dp(10);
        errorOverlay.addView(errorText, errorParams);

        TextView retry = primaryButton("Try again");
        LinearLayout.LayoutParams retryParams = new LinearLayout.LayoutParams(
                dp(200), dp(48));
        retryParams.topMargin = dp(22);
        retry.setOnClickListener(v -> retryConnection());
        errorOverlay.addView(retry, retryParams);

        TextView changePc = outlineButton("Change PC");
        LinearLayout.LayoutParams changeParams = new LinearLayout.LayoutParams(
                dp(200), dp(48));
        changeParams.topMargin = dp(10);
        changePc.setOnClickListener(v -> disconnect());
        errorOverlay.addView(changePc, changeParams);

        webFrame.addView(errorOverlay, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    /* ------------------------------------------------------------------ */
    /* Connection                                                          */
    /* ------------------------------------------------------------------ */

    private void connectManual() {
        String raw = addressInput.getText() == null ? "" : addressInput.getText().toString().trim();
        if (raw.isEmpty()) {
            toast("Enter your PC's address first.");
            return;
        }
        if (!raw.contains("://")) {
            raw = "http://" + raw;
        }
        String host;
        int port;
        try {
            Uri uri = Uri.parse(raw);
            host = uri.getHost();
            port = uri.getPort() > 0 ? uri.getPort() : DEFAULT_PORT;
        } catch (Exception e) {
            toast("That doesn't look like an address.");
            return;
        }
        if (host == null || host.isEmpty()) {
            toast("That doesn't look like an address.");
            return;
        }
        hideKeyboard();
        String label = host + (port == DEFAULT_PORT ? "" : ":" + port);
        connectToHost(host, port, label);
    }

    private void connectToHost(String host, int port, String label) {
        if (connecting) return;
        connecting = true;
        setStatus("Connecting to " + label + "...");
        new Thread(() -> {
            try {
                InetAddress address = InetAddress.getByName(host);
                startProxy(address, port, label);
            } catch (Exception e) {
                failConnection(label, e);
            }
        }, "aa-resolve").start();
    }

    private void connectToAddress(InetAddress address, int port, String label) {
        if (connecting) return;
        connecting = true;
        setStatus("Connecting to " + label + "...");
        new Thread(() -> startProxy(address, port, label), "aa-connect").start();
    }

    /** Runs on a worker thread: opens the loopback relay and hands it to the UI thread. */
    private void startProxy(InetAddress address, int port, String label) {
        try {
            LoopbackProxy created = new LoopbackProxy(address, port);
            mainHandler.post(() -> onConnected(created, label, address, port));
        } catch (Exception e) {
            failConnection(label, e);
        }
    }

    private void onConnected(LoopbackProxy created, String label, InetAddress address, int port) {
        connecting = false;
        if (isFinishing() || isDestroyed()) {
            created.close();
            return;
        }
        if (proxy != null) {
            proxy.close();
        }
        proxy = created;
        stopDiscovery();

        String hostText = address.getHostAddress();
        String stored = hostText + (port == DEFAULT_PORT ? "" : ":" + port);
        prefs().edit().putString(PREF_LAST, stored).apply();

        pcTitle.setText(label);
        pcSubtitle.setText("Direct local link - " + hostText + ":" + port);
        setupScroll.setVisibility(View.GONE);
        webContainer.setVisibility(View.VISIBLE);
        errorOverlay.setVisibility(View.GONE);
        loadingOverlay.setVisibility(View.VISIBLE);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        ensureWebView();
        webView.loadUrl("http://127.0.0.1:" + created.getPort() + "/");
    }

    private void failConnection(String label, Exception error) {
        Log.w(TAG, "Could not connect to " + label, error);
        mainHandler.post(() -> {
            connecting = false;
            if (isFinishing() || isDestroyed()) return;
            setStatus("Could not reach " + label + " - check the address and firewall.");
            toast("Connection failed. Make sure the PC app is streaming.");
        });
    }

    private void disconnect() {
        if (proxy != null) {
            proxy.close();
            proxy = null;
        }
        destroyWebView();
        webContainer.setVisibility(View.GONE);
        setupScroll.setVisibility(View.VISIBLE);
        getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        connecting = false;
        setStatus("Looking for your PC...");
        startDiscovery();
    }

    private void retryConnection() {
        errorOverlay.setVisibility(View.GONE);
        loadingOverlay.setVisibility(View.VISIBLE);
        if (webView == null) {
            if (proxy == null) {
                disconnect();
                return;
            }
            ensureWebView();
            webView.loadUrl("http://127.0.0.1:" + proxy.getPort() + "/");
            return;
        }
        webView.reload();
    }

    /* ------------------------------------------------------------------ */
    /* WebView                                                             */
    /* ------------------------------------------------------------------ */

    private void ensureWebView() {
        if (webView != null) return;
        WebView view = new WebView(this);
        view.setBackgroundColor(BG);
        view.setOverScrollMode(View.OVER_SCROLL_NEVER);

        WebSettings settings = view.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setMediaPlaybackRequiresUserGesture(false);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setSupportZoom(false);
        settings.setBuiltInZoomControls(false);
        settings.setDisplayZoomControls(false);
        settings.setUseWideViewPort(true);
        settings.setLoadWithOverviewMode(true);
        settings.setCacheMode(WebSettings.LOAD_DEFAULT);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE);

        view.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onConsoleMessage(android.webkit.ConsoleMessage message) {
                Log.d(TAG, "web: " + message.message() + " (" + message.sourceId() + ":"
                        + message.lineNumber() + ")");
                return true;
            }
        });

        view.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView web, WebResourceRequest request) {
                Uri uri = request.getUrl();
                String host = uri.getHost();
                if (host == null || "127.0.0.1".equals(host) || "localhost".equals(host)) {
                    return false;
                }
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, uri));
                } catch (Exception ignored) {
                }
                return true;
            }

            @Override
            public void onPageFinished(WebView web, String url) {
                loadingOverlay.setVisibility(View.GONE);
            }

            @Override
            public void onReceivedError(WebView web, WebResourceRequest request, WebResourceError error) {
                if (request.isForMainFrame()) {
                    showWebError("The relay could not load the player from your PC. "
                            + (error.getDescription() == null ? "" : error.getDescription()));
                }
            }

            @Override
            public void onReceivedHttpError(WebView web, WebResourceRequest request,
                                            android.webkit.WebResourceResponse response) {
                if (request.isForMainFrame() && response.getStatusCode() >= 400) {
                    showWebError("Your PC answered with HTTP " + response.getStatusCode()
                            + ". Restart Audio Auxilary and try again.");
                }
            }

            @Override
            public boolean onRenderProcessGone(WebView web, RenderProcessGoneDetail detail) {
                destroyWebView();
                loadingOverlay.setVisibility(View.GONE);
                showWebError("The web player stopped unexpectedly. Tap Try again to reconnect.");
                return true;
            }
        });

        boolean debuggable = (getApplicationInfo().flags
                & android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) != 0;
        WebView.setWebContentsDebuggingEnabled(debuggable);

        webFrame.addView(view, 0, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        webView = view;
    }

    private void showWebError(String message) {
        loadingOverlay.setVisibility(View.GONE);
        errorText.setText(message);
        errorOverlay.setVisibility(View.VISIBLE);
    }

    private void destroyWebView() {
        if (webView == null) return;
        ViewGroup parent = (ViewGroup) webView.getParent();
        if (parent != null) {
            parent.removeView(webView);
        }
        webView.stopLoading();
        webView.loadUrl("about:blank");
        webView.clearHistory();
        webView.removeAllViews();
        webView.destroy();
        webView = null;
    }

    @Override
    public void onBackPressed() {
        if (webContainer.getVisibility() == View.VISIBLE) {
            disconnect();
            return;
        }
        super.onBackPressed();
    }

    /* ------------------------------------------------------------------ */
    /* mDNS discovery                                                      */
    /* ------------------------------------------------------------------ */

    private void startDiscovery() {
        if (nsdManager == null || discovering) return;
        servers.clear();
        refreshServerList();
        setStatus("Searching your Wi-Fi for Audio Auxilary...");
        acquireMulticast();

        discoveryListener = new NsdManager.DiscoveryListener() {
            @Override
            public void onStartDiscoveryFailed(String serviceType, int errorCode) {
                if (discoveryListener != this) return;
                discovering = false;
                releaseMulticast();
                ui(() -> setStatus("Network discovery unavailable - connect manually below."));
            }

            @Override
            public void onStopDiscoveryFailed(String serviceType, int errorCode) {
                if (discoveryListener != this) return;
                discovering = false;
                releaseMulticast();
            }

            @Override
            public void onDiscoveryStarted(String serviceType) {
                if (discoveryListener != this) return;
                ui(() -> {
                    if (servers.isEmpty()) {
                        setStatus("Searching your Wi-Fi for Audio Auxilary...");
                    }
                });
            }

            @Override
            public void onDiscoveryStopped(String serviceType) {
                if (discoveryListener != this) return;
                discovering = false;
            }

            @Override
            public void onServiceFound(NsdServiceInfo info) {
                if (discoveryListener != this) return;
                String type = info.getServiceType();
                if (type == null || !type.startsWith("_audioaux")) return;
                synchronized (resolveQueue) {
                    resolveQueue.add(info);
                }
                resolveNext();
            }

            @Override
            public void onServiceLost(NsdServiceInfo info) {
                if (discoveryListener != this) return;
                ui(() -> removeServer(info.getServiceName()));
            }
        };

        discovering = true;
        try {
            nsdManager.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, discoveryListener);
        } catch (Exception e) {
            discovering = false;
            releaseMulticast();
            setStatus("Network discovery unavailable - connect manually below.");
        }
    }

    private void stopDiscovery() {
        if (discoveryListener != null && nsdManager != null) {
            try {
                nsdManager.stopServiceDiscovery(discoveryListener);
            } catch (Exception ignored) {
            }
        }
        discoveryListener = null;
        discovering = false;
        synchronized (resolveQueue) {
            resolveQueue.clear();
        }
        resolving = false;
        releaseMulticast();
    }

    private void resolveNext() {
        NsdServiceInfo next;
        synchronized (resolveQueue) {
            if (resolving) return;
            next = resolveQueue.poll();
            if (next == null) return;
            resolving = true;
        }
        try {
            nsdManager.resolveService(next, new NsdManager.ResolveListener() {
                @Override
                public void onResolveFailed(NsdServiceInfo info, int errorCode) {
                    finishResolve();
                }

                @Override
                public void onServiceResolved(NsdServiceInfo info) {
                    InetAddress host = resolveHost(info);
                    if (host != null) {
                        ServerEntry entry = new ServerEntry(
                                info.getServiceName(), host, info.getPort());
                        ui(() -> addServer(entry));
                    }
                    finishResolve();
                }
            });
        } catch (Exception e) {
            finishResolve();
        }
    }

    @SuppressWarnings("deprecation")
    private static InetAddress resolveHost(NsdServiceInfo info) {
        if (Build.VERSION.SDK_INT >= 34) {
            java.util.List<InetAddress> addresses = info.getHostAddresses();
            if (addresses != null && !addresses.isEmpty()) {
                return addresses.get(0);
            }
        }
        return info.getHost();
    }

    private void finishResolve() {
        synchronized (resolveQueue) {
            resolving = false;
        }
        resolveNext();
    }

    private void addServer(ServerEntry entry) {
        for (ServerEntry existing : servers) {
            if (existing.host.equals(entry.host) && existing.port == entry.port) {
                return;
            }
        }
        servers.add(entry);
        refreshServerList();
        setStatus(servers.size() == 1
                ? "Found 1 PC on your Wi-Fi"
                : "Found " + servers.size() + " PCs on your Wi-Fi");
    }

    private void removeServer(String serviceName) {
        boolean removed = servers.removeIf(entry -> entry.serviceName.equals(serviceName));
        if (removed) {
            refreshServerList();
            setStatus(servers.isEmpty()
                    ? "Searching your Wi-Fi for Audio Auxilary..."
                    : (servers.size() == 1
                            ? "Found 1 PC on your Wi-Fi"
                            : "Found " + servers.size() + " PCs on your Wi-Fi"));
        }
    }

    private void refreshServerList() {
        serverList.removeAllViews();
        if (servers.isEmpty()) {
            TextView empty = text(
                    "No PCs found yet. Make sure Audio Auxilary is running on your PC "
                            + "with mDNS enabled, or type its address below.",
                    12, DIM, Typeface.NORMAL);
            empty.setLineSpacing(dp(3), 1f);
            empty.setPadding(dp(4), dp(8), dp(4), dp(8));
            serverList.addView(empty, matchWidth());
            return;
        }
        for (ServerEntry entry : servers) {
            serverList.addView(serverCard(entry), serverCardParams());
        }
    }

    private View serverCard(ServerEntry entry) {
        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.HORIZONTAL);
        card.setGravity(Gravity.CENTER_VERTICAL);
        card.setPadding(dp(16), dp(13), dp(14), dp(13));
        card.setBackground(new RippleDrawable(
                ColorStateList.valueOf(0x22FFFFFF), rounded(PANEL, 16, STROKE, 1), null));
        card.setClickable(true);
        card.setFocusable(true);

        View dot = new View(this);
        dot.setBackground(rounded(GREEN, 4, 0, 0));
        LinearLayout.LayoutParams dotParams = new LinearLayout.LayoutParams(dp(8), dp(8));
        dotParams.rightMargin = dp(12);
        card.addView(dot, dotParams);

        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        card.addView(column, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView name = text(displayName(entry.serviceName), 15, TEXT, Typeface.BOLD);
        name.setSingleLine(true);
        name.setEllipsize(android.text.TextUtils.TruncateAt.END);
        column.addView(name);

        String address = entry.host.getHostAddress() + ":" + entry.port;
        TextView host = text(address, 11, MUTED, Typeface.NORMAL);
        host.setSingleLine(true);
        host.setEllipsize(android.text.TextUtils.TruncateAt.END);
        column.addView(host);

        TextView chevron = text("\u203A", 22, DIM, Typeface.NORMAL);
        chevron.setPadding(dp(10), 0, 0, 0);
        card.addView(chevron);

        card.setOnClickListener(v -> {
            hideKeyboard();
            String label = displayName(entry.serviceName);
            connectToAddress(entry.host, entry.port, label);
        });
        return card;
    }

    private LinearLayout.LayoutParams serverCardParams() {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.bottomMargin = dp(8);
        return params;
    }

    private static String displayName(String serviceName) {
        if (serviceName == null || serviceName.isEmpty()) return "Audio Auxilary";
        String prefix = "Audio Auxilary on ";
        return serviceName.startsWith(prefix) ? serviceName.substring(prefix.length()) : serviceName;
    }

    private void acquireMulticast() {
        try {
            if (multicastLock == null) {
                WifiManager wifi = (WifiManager) getApplicationContext()
                        .getSystemService(Context.WIFI_SERVICE);
                if (wifi != null) {
                    multicastLock = wifi.createMulticastLock("audioaux-mdns");
                    multicastLock.setReferenceCounted(false);
                }
            }
            if (multicastLock != null && !multicastLock.isHeld()) {
                multicastLock.acquire();
            }
        } catch (Exception ignored) {
        }
    }

    private void releaseMulticast() {
        try {
            if (multicastLock != null && multicastLock.isHeld()) {
                multicastLock.release();
            }
        } catch (Exception ignored) {
        }
    }

    /* ------------------------------------------------------------------ */
    /* Small UI helpers                                                    */
    /* ------------------------------------------------------------------ */

    private void ui(Runnable action) {
        mainHandler.post(() -> {
            if (!isFinishing() && !isDestroyed()) {
                action.run();
            }
        });
    }

    private void setStatus(String message) {
        if (statusView != null) statusView.setText(message);
    }

    private void toast(String message) {
        Toast.makeText(this, message, Toast.LENGTH_SHORT).show();
    }

    private void hideKeyboard() {
        try {
            InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
            if (imm != null && getCurrentFocus() != null) {
                imm.hideSoftInputFromWindow(getCurrentFocus().getWindowToken(), 0);
            }
        } catch (Exception ignored) {
        }
    }

    private int dp(float value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private LinearLayout.LayoutParams matchWidth() {
        return new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
    }

    private void addSpace(LinearLayout parent, int dp) {
        View spacer = new View(this);
        parent.addView(spacer, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(dp)));
    }

    private TextView text(String value, float sizeSp, int color, int style) {
        TextView view = new TextView(this);
        view.setText(value);
        view.setTextSize(sizeSp);
        view.setTextColor(color);
        view.setTypeface(Typeface.create("sans-serif", style));
        view.setIncludeFontPadding(false);
        return view;
    }

    private TextView primaryButton(String label) {
        TextView button = text(label, 15, Color.WHITE, Typeface.BOLD);
        button.setGravity(Gravity.CENTER);
        button.setPadding(dp(20), 0, dp(20), 0);
        GradientDrawable fill = gradient(0xFF7C5CFF, 0xFF3E8EFF, 16);
        button.setBackground(new RippleDrawable(
                ColorStateList.valueOf(0x33FFFFFF), fill, null));
        button.setClickable(true);
        button.setFocusable(true);
        return button;
    }

    private TextView outlineButton(String label) {
        TextView button = text(label, 14, TEXT, Typeface.BOLD);
        button.setGravity(Gravity.CENTER);
        button.setPadding(dp(20), 0, dp(20), 0);
        GradientDrawable fill = rounded(PANEL, 16, 0x44FFFFFF, 1);
        button.setBackground(new RippleDrawable(
                ColorStateList.valueOf(0x22FFFFFF), fill, null));
        button.setClickable(true);
        button.setFocusable(true);
        return button;
    }

    private GradientDrawable rounded(int fill, float radiusDp, int strokeColor, float strokeDp) {
        GradientDrawable drawable = new GradientDrawable();
        drawable.setColor(fill);
        drawable.setCornerRadius(dp(radiusDp));
        if (strokeColor != 0) {
            drawable.setStroke(dp(strokeDp), strokeColor);
        }
        return drawable;
    }

    private GradientDrawable gradient(int start, int end, float radiusDp) {
        GradientDrawable drawable = new GradientDrawable(
                GradientDrawable.Orientation.TL_BR, new int[]{start, end});
        drawable.setCornerRadius(dp(radiusDp));
        return drawable;
    }

    @Override
    protected void onDestroy() {
        stopDiscovery();
        if (proxy != null) {
            proxy.close();
            proxy = null;
        }
        destroyWebView();
        super.onDestroy();
    }
}
