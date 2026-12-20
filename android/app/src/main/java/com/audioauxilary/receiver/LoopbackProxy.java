package com.audioauxilary.receiver;

import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Tiny loopback TCP relay used by the WebView.
 *
 * <p>Chromium only exposes secure-context APIs such as WebCodecs and
 * AudioWorklet on HTTPS or localhost. Phones talk to the PC over plain HTTP on
 * the LAN, so the WebView loads {@code http://127.0.0.1:<localPort>/} and this
 * relay forwards every byte to {@code <pc>:<port>}. HTTP requests and the
 * WebSocket upgrade are just TCP after the handshake, so a raw bidirectional
 * copy is enough.</p>
 */
public final class LoopbackProxy implements Closeable {

    private final ServerSocket server;
    private final InetAddress upstreamAddress;
    private final int upstreamPort;
    private final ExecutorService pool;
    private final AtomicBoolean running = new AtomicBoolean(true);

    public LoopbackProxy(InetAddress upstreamAddress, int upstreamPort) throws IOException {
        this.upstreamAddress = upstreamAddress;
        this.upstreamPort = upstreamPort;
        this.server = new ServerSocket(0, 32, InetAddress.getByName("127.0.0.1"));
        this.pool = Executors.newCachedThreadPool(r -> {
            Thread thread = new Thread(r, "aa-loopback-proxy");
            thread.setDaemon(true);
            return thread;
        });
        pool.execute(this::acceptLoop);
    }

    /** Local port the WebView should connect to. */
    public int getPort() {
        return server.getLocalPort();
    }

    private void acceptLoop() {
        while (running.get()) {
            try {
                Socket client = server.accept();
                client.setTcpNoDelay(true);
                pool.execute(() -> handle(client));
            } catch (IOException e) {
                if (running.get()) {
                    System.err.println("AudioAuxilary proxy accept failed: " + e);
                }
            }
        }
    }

    private void handle(Socket client) {
        Socket upstream = null;
        try {
            upstream = new Socket();
            upstream.setTcpNoDelay(true);
            upstream.connect(new InetSocketAddress(upstreamAddress, upstreamPort), 8000);

            final Socket up = upstream;
            Thread toUpstream = new Thread(() -> pump(client, up), "aa-proxy-to-pc");
            Thread toClient = new Thread(() -> pump(up, client), "aa-proxy-to-phone");
            toUpstream.setDaemon(true);
            toClient.setDaemon(true);
            toUpstream.start();
            toClient.start();
            toUpstream.join();
            toClient.join();
        } catch (Exception e) {
            System.err.println("AudioAuxilary proxy connection failed: " + e);
        } finally {
            closeQuietly(client);
            closeQuietly(upstream);
        }
    }

    private static void pump(Socket in, Socket out) {
        byte[] buffer = new byte[16 * 1024];
        try (InputStream input = in.getInputStream(); OutputStream output = out.getOutputStream()) {
            int read;
            while ((read = input.read(buffer)) != -1) {
                output.write(buffer, 0, read);
                output.flush();
            }
            out.shutdownOutput();
        } catch (IOException ignored) {
            // Either side closing is the normal end of a request or socket.
        } finally {
            closeQuietly(in);
            closeQuietly(out);
        }
    }

    private static void closeQuietly(Socket socket) {
        if (socket == null) return;
        try {
            socket.close();
        } catch (IOException ignored) {
        }
    }

    @Override
    public void close() {
        running.set(false);
        try {
            server.close();
        } catch (IOException ignored) {
        }
        pool.shutdownNow();
    }
}
