class Gwae < Formula
  desc "Scrolling terminal multiplexer for macOS; panes never shrink"
  homepage "https://github.com/hongnoul/gwae"
  license "MIT"

  if Hardware::CPU.arm?
    url "https://github.com/hongnoul/gwae/releases/download/v1.9.0/gwae-aarch64-apple-darwin.tar.gz"
    sha256 "0c3b3e6f2e1cb876918de86d0240151501afd395e750478b3da8b72e020ba473"
  else
    url "https://github.com/hongnoul/gwae/releases/download/v1.9.0/gwae-x86_64-apple-darwin.tar.gz"
    sha256 "16977f64792f47701357dafc4fa17c04631a5c3290702c1943cfef4a08464e5f"
  end

  def install
    bin.install "gwae"
  end

  def caveats
    <<~EOS
      ▄▄▄▄ ▄ ▄
       ▄ █ █▄█   welcome to gwae — panes that never shrink.
       █ █ █ █   installed and on your PATH, nothing to configure.
       █ ▀ █ █   ready. run 'gwae' to get started.
      ▀▀▀▀ ▀ ▀
    EOS
  end

  test do
    system "#{bin}/gwae", "doctor"
  end
end
