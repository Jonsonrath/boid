// java X11Test.java window|full : a Swing (X11) program: prints what it sees, has a popup menu to open with a right click
import java.awt.*; import java.awt.event.*; import javax.swing.*;
public class X11Test {
  public static void main(String[] a) { SwingUtilities.invokeLater(() -> {
    System.out.println("screen " + Toolkit.getDefaultToolkit().getScreenSize().width + "x" + Toolkit.getDefaultToolkit().getScreenSize().height);
    JFrame f = new JFrame("x11java"); f.setDefaultCloseOperation(JFrame.EXIT_ON_CLOSE);
    JTextArea t = new JTextArea("Sharpness: The quick brown fox 0123456789 iIlL1\n"); t.setFont(new Font(Font.SANS_SERIF, Font.PLAIN, 14));
    JPopupMenu m = new JPopupMenu(); for (int i = 1; i <= 8; i++) { JMenuItem it = new JMenuItem("menu entry number " + i); it.addActionListener(e -> System.out.println("chose " + e.getActionCommand())); m.add(it); }
    t.addMouseListener(new MouseAdapter() { public void mousePressed(MouseEvent e) { if (SwingUtilities.isRightMouseButton(e)) m.show(t, e.getX(), e.getY()); } });
    f.add(t); f.setSize(500, 300); f.setVisible(true);
    if (a[0].equals("full")) GraphicsEnvironment.getLocalGraphicsEnvironment().getDefaultScreenDevice().setFullScreenWindow(f);
    new javax.swing.Timer(3000, e -> System.out.println("frame " + f.getWidth() + "x" + f.getHeight() + " at " + f.getX() + "," + f.getY())).start();
  }); }
}
