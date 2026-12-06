package com.droidspaces.console;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.io.OutputStreamWriter;
import java.net.HttpURLConnection;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.NetworkInterface;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.Enumeration;
import java.util.List;

public class ConsoleService extends Service {
    public static final int PORT = 7681;
    public static final String APP_VERSION = "0.1.4";
    public static final String DATA_DIR = "/data/adb/ds-console";
    public static final String ACTION_START = "com.droidspaces.console.ACTION_START";
    public static final String ACTION_RESTART = "com.droidspaces.console.ACTION_RESTART";
    public static final String ACTION_STOP = "com.droidspaces.console.ACTION_STOP";

    private static final String PREFS_NAME = "ds_console_prefs";
    private static final String KEY_APP_TOKEN = "app_token";
    private static final String CHANNEL_ID = "ds_console_service";
    private static final int NOTIF_ID = 7681;

    public static volatile String currentAppToken = null;
    public static volatile String currentAppTokenFp = null;
    public static volatile boolean isStarting = false;
    public static volatile boolean isRunning = false;
    public static volatile String lastError = null;
    public static volatile String lastLanUrl = null;

    private Process suProcess;

    @Override
    public void onCreate() {
        super.onCreate();
        createNotificationChannel();
        ensurePersistentAppToken();
    }

    private synchronized void ensurePersistentAppToken() {
        if (currentAppToken != null && !currentAppToken.isEmpty()) {
            return;
        }
        SharedPreferences prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE);
        String saved = prefs.getString(KEY_APP_TOKEN, null);
        if (saved == null || saved.length() < 32) {
            saved = generateRandomHex(32);
            prefs.edit().putString(KEY_APP_TOKEN, saved).apply();
        }
        currentAppToken = saved;
        currentAppTokenFp = sha256HexPrefix16(saved);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        ensurePersistentAppToken();
        String action = intent != null ? intent.getAction() : ACTION_START;

        if (ACTION_STOP.equals(action)) {
            stopDaemonProcess();
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
            return START_NOT_STICKY;
        }

        startForegroundCompat(buildNotification("正在连接 Droidspaces Console 引擎..."));

        if (ACTION_RESTART.equals(action)) {
            stopDaemonProcess();
            launchDaemonAsync(true);
        } else if (!isRunning && !isStarting) {
            launchDaemonAsync(false);
        } else if (isRunning) {
            updateNotificationWithLan();
        }

        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        // Keep the root daemon alive across task swipes unless explicitly stopped via ACTION_STOP.
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void launchDaemonAsync(final boolean forceRestart) {
        isStarting = true;
        isRunning = false;
        lastError = null;

        final String binPath = new File(getApplicationInfo().nativeLibraryDir, "libds_console.so").getAbsolutePath();
        final String token = currentAppToken;
        final String expectedFp = currentAppTokenFp;

        new Thread(() -> {
            try {
                // If an existing daemon is already running with matching version & token fingerprint,
                // adopt it immediately so active background terminal sessions stay alive!
                if (!forceRestart && checkHealthMatches(expectedFp, APP_VERSION)) {
                    isRunning = true;
                    isStarting = false;
                    updateNotificationWithLan();
                    return;
                }

                File binFile = new File(binPath);
                if (!binFile.exists()) {
                    lastError = "核心引擎不存在: " + binPath;
                    isStarting = false;
                    return;
                }

                ProcessBuilder pb = new ProcessBuilder("su");
                pb.redirectErrorStream(true);
                Process proc = pb.start();
                suProcess = proc;

                // Stop any stale daemon first and wait until it exits before starting the new binary.
                String script =
                        "mkdir -p " + DATA_DIR + "\n" +
                        "if [ -f " + DATA_DIR + "/ds-console.pid ]; then\n" +
                        "  OLD=$(cat " + DATA_DIR + "/ds-console.pid 2>/dev/null)\n" +
                        "  if [ -n \"$OLD\" ] && kill -0 \"$OLD\" 2>/dev/null; then\n" +
                        "    kill \"$OLD\" 2>/dev/null || true\n" +
                        "    i=0\n" +
                        "    while kill -0 \"$OLD\" 2>/dev/null && [ $i -lt 20 ]; do\n" +
                        "      sleep 0.1\n" +
                        "      i=$((i + 1))\n" +
                        "    done\n" +
                        "    kill -9 \"$OLD\" 2>/dev/null || true\n" +
                        "  fi\n" +
                        "fi\n" +
                        "export DS_CONSOLE_APP_TOKEN='" + token + "'\n" +
                        "nohup '" + binPath + "' --port " + PORT + " --data-dir " + DATA_DIR + " > " + DATA_DIR + "/daemon.log 2>&1 < /dev/null &\n" +
                        "echo $! > " + DATA_DIR + "/ds-console.pid\n" +
                        "exit 0\n";

                try (OutputStreamWriter writer = new OutputStreamWriter(proc.getOutputStream(), StandardCharsets.UTF_8)) {
                    writer.write(script);
                    writer.flush();
                }

                StringBuilder suOutput = new StringBuilder();
                try (BufferedReader reader = new BufferedReader(
                        new InputStreamReader(proc.getInputStream(), StandardCharsets.UTF_8))) {
                    String line;
                    while ((line = reader.readLine()) != null) {
                        suOutput.append(line).append('\n');
                    }
                }

                int exitCode = proc.waitFor();
                if (exitCode != 0) {
                    isRunning = false;
                    isStarting = false;
                    String msg = suOutput.toString().trim();
                    lastError = "Root 启动失败 (code " + exitCode + ")" +
                            (msg.isEmpty() ? "\n请确认已在 KernelSU / Magisk 中授予本应用 Root 权限。" : "\n" + msg);
                    return;
                }

                // Wait specifically until the NEW daemon responds with matching version + app_token_fp
                for (int i = 0; i < 50; i++) {
                    if (checkHealthMatches(expectedFp, APP_VERSION)) {
                        isRunning = true;
                        isStarting = false;
                        updateNotificationWithLan();
                        return;
                    }
                    Thread.sleep(150);
                }

                isRunning = false;
                isStarting = false;
                lastError = "引擎启动超时，请检查 " + DATA_DIR + "/daemon.log";
            } catch (Exception e) {
                isRunning = false;
                isStarting = false;
                lastError = "无法获取 Root 权限或启动引擎失败: " + e.getMessage();
            }
        }, "ds-console-launcher").start();
    }

    private void stopDaemonProcess() {
        isRunning = false;
        isStarting = false;
        Process proc = suProcess;
        suProcess = null;
        if (proc != null) {
            proc.destroy();
        }
        new Thread(() -> {
            try {
                Process killer = new ProcessBuilder(
                        "su", "-c",
                        "if [ -f " + DATA_DIR + "/ds-console.pid ]; then kill $(cat " + DATA_DIR + "/ds-console.pid) 2>/dev/null; rm -f " + DATA_DIR + "/ds-console.pid; fi"
                ).start();
                killer.waitFor();
            } catch (Exception ignored) {
            }
        }, "ds-console-stop").start();
    }

    public static boolean checkHealthMatches(String expectedFp, String expectedVersion) {
        if (expectedFp == null || expectedFp.isEmpty()) {
            return false;
        }
        HttpURLConnection conn = null;
        try {
            URL url = new URL("http://127.0.0.1:" + PORT + "/api/health");
            conn = (HttpURLConnection) url.openConnection();
            conn.setConnectTimeout(400);
            conn.setReadTimeout(400);
            if (conn.getResponseCode() != 200) {
                return false;
            }
            StringBuilder sb = new StringBuilder();
            try (BufferedReader reader = new BufferedReader(
                    new InputStreamReader(conn.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = reader.readLine()) != null) {
                    sb.append(line);
                }
            }
            String body = sb.toString();
            return body.contains("\"app_token_fp\":\"" + expectedFp + "\"")
                    && body.contains("\"version\":\"" + expectedVersion + "\"");
        } catch (Exception e) {
            return false;
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private void updateNotificationWithLan() {
        String lan = detectBestLanUrl();
        lastLanUrl = lan;
        String text = (lan != null)
                ? "电脑直连: " + lan + " (需验证)"
                : "本机服务已就绪: http://127.0.0.1:" + PORT;
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm != null) {
            nm.notify(NOTIF_ID, buildNotification(text));
        }
    }

    private static String detectBestLanUrl() {
        try {
            List<String[]> candidates = new ArrayList<>();
            Enumeration<NetworkInterface> ifaces = NetworkInterface.getNetworkInterfaces();
            while (ifaces != null && ifaces.hasMoreElements()) {
                NetworkInterface ni = ifaces.nextElement();
                if (!ni.isUp() || ni.isLoopback()) continue;
                String name = ni.getName();
                if (name.startsWith("ds-") || name.startsWith("docker") || name.startsWith("veth")) continue;
                Enumeration<InetAddress> addrs = ni.getInetAddresses();
                while (addrs.hasMoreElements()) {
                    InetAddress addr = addrs.nextElement();
                    if (addr instanceof Inet4Address && !addr.isLoopbackAddress()) {
                        String ip = addr.getHostAddress();
                        if (ip != null && !ip.startsWith("172.28.")) {
                            candidates.add(new String[]{name, ip});
                        }
                    }
                }
            }
            Collections.sort(candidates, Comparator.comparingInt(a -> ifacePriority(a[0])));
            if (!candidates.isEmpty()) {
                return "http://" + candidates.get(0)[1] + ":" + PORT;
            }
        } catch (Exception ignored) {
        }
        return null;
    }

    private static int ifacePriority(String name) {
        if (name.startsWith("wlan") || name.startsWith("wifi") || name.startsWith("swlan") || name.startsWith("ap")) {
            return 0;
        }
        if (name.startsWith("rndis") || name.startsWith("usb") || name.startsWith("ncm") || name.startsWith("eth") || name.startsWith("en")) {
            return 1;
        }
        if (name.startsWith("tailscale") || name.startsWith("wg") || name.startsWith("tun")) {
            return 2;
        }
        if (name.startsWith("rmnet") || name.startsWith("ccmni") || name.startsWith("pdp")) {
            return 9;
        }
        return 5;
    }

    private void createNotificationChannel() {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm != null) {
            NotificationChannel channel = new NotificationChannel(
                    CHANNEL_ID,
                    "Droidspaces Console 服务",
                    NotificationManager.IMPORTANCE_LOW
            );
            channel.setDescription("保持 Droidspaces 终端会话与局域网 Web 调试服务后台运行");
            nm.createNotificationChannel(channel);
        }
    }

    private Notification buildNotification(String text) {
        Intent openIntent = new Intent(this, MainActivity.class);
        openIntent.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent openPi = PendingIntent.getActivity(
                this, 0, openIntent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

        Intent stopIntent = new Intent(this, ConsoleService.class);
        stopIntent.setAction(ACTION_STOP);
        PendingIntent stopPi = PendingIntent.getService(
                this, 1, stopIntent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

        return new Notification.Builder(this, CHANNEL_ID)
                .setContentTitle("Droidspaces Console 运行中")
                .setContentText(text)
                .setSmallIcon(R.drawable.ic_stat_terminal)
                .setOngoing(true)
                .setContentIntent(openPi)
                .addAction(new Notification.Action.Builder(null, "停止服务", stopPi).build())
                .build();
    }

    private void startForegroundCompat(Notification notification) {
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIF_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(NOTIF_ID, notification);
        }
    }

    private static String generateRandomHex(int numBytes) {
        byte[] bytes = new byte[numBytes];
        new SecureRandom().nextBytes(bytes);
        StringBuilder sb = new StringBuilder(numBytes * 2);
        for (byte b : bytes) {
            sb.append(String.format("%02x", b & 0xff));
        }
        return sb.toString();
    }

    private static String sha256HexPrefix16(String input) {
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            byte[] digest = md.digest(input.getBytes(StandardCharsets.UTF_8));
            StringBuilder sb = new StringBuilder(16);
            for (int i = 0; i < 8; i++) {
                sb.append(String.format("%02x", digest[i] & 0xff));
            }
            return sb.toString();
        } catch (Exception e) {
            return "";
        }
    }
}
