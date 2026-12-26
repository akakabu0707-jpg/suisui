
Add-Type @"
using System; using System.Runtime.InteropServices;
[ComImport, Guid("85CB6900-4D95-11CF-960C-0080C7F4EE85"), InterfaceType(ComInterfaceType.InterfaceIsDual)]
public interface ISW { int Count {get;} [return: MarshalAs(UnmanagedType.IDispatch)] object Item(object i); [return: MarshalAs(UnmanagedType.IUnknown)] object _NewEnum();
 int Register([MarshalAs(UnmanagedType.IDispatch)] object p, int h, int c); int RegisterPending(int t, ref object a, ref object b, int c); void Revoke(int c); void OnNavigate(int c, ref object v); void OnActivated(int c, bool a);
 [return: MarshalAs(UnmanagedType.IDispatch)] object FindWindowSW(ref object a, ref object b, int c, out int h, int o); }
[ComImport, Guid("6d5140c1-7436-11ce-8034-00aa006009fa"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface ISP { [PreserveSig] int QueryService(ref Guid s, ref Guid r, out IntPtr o); }
public class P {
 public static string Go(string path) { string s=""; var t=Type.GetTypeFromCLSID(new Guid("9BA05972-F6A8-11CF-A442-00A0C90A8F39")); var w=(ISW)Activator.CreateInstance(t);
  for (int c=0;c<4;c++) foreach (int o in new[]{0,1,2,3}) { try { object a=path, b=null; int h; object d=w.FindWindowSW(ref a, ref b, c, out h, o); s+="class "+c+" opt "+o+" hwnd "+h+" disp "+(d!=null)+"\n";
    if (d!=null) { var u=Marshal.GetIUnknownForObject(d); foreach (var g in new[]{"6d5140c1-7436-11ce-8034-00aa006009fa","0002DF05-0000-0000-C000-000000000046","000214E2-0000-0000-C000-000000000046","D30C1661-CDAF-11D0-8A3E-00C04FC9E26E"}) { var G=new Guid(g); IntPtr q; s+="  QI "+g.Substring(0,8)+" "+Marshal.QueryInterface(u, ref G, out q).ToString("x")+"\n"; }
     try { var sp=(ISP)d; Guid sid=new Guid("4C96BE40-915C-11CF-99D3-00AA004AE837"), iid=new Guid("000214E2-0000-0000-C000-000000000046"); IntPtr q; s+="  QS "+sp.QueryService(ref sid, ref iid, out q).ToString("x")+"\n"; } catch(Exception e) { s+="  "+e.Message+"\n"; } } } catch(Exception e) { s+="class "+c+" opt "+o+" "+e.Message+"\n"; } } return s; } }
"@
[P]::Go($args[0])
