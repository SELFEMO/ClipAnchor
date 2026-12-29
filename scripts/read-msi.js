// 借助 Windows Installer COM 接口读取 MSI 摘要模板与属性表，供发布校验脚本核验架构、版本与语言。
// Read MSI SummaryInformation Template and Property rows via COM for release verification.
if (WScript.Arguments.length !== 1 || !WScript.Arguments.Item(0)) {
  WScript.Echo('Usage: cscript read-msi.js <file.msi>');
  WScript.Quit(1);
}
var installer = new ActiveXObject('WindowsInstaller.Installer');
var database = installer.OpenDatabase(WScript.Arguments.Item(0), 0);
WScript.Echo(database.SummaryInformation(0).Property(7));

var properties = ['ProductVersion', 'ProductLanguage'];
for (var i = 0; i < properties.length; i++) {
  var view = database.OpenView("SELECT `Value` FROM `Property` WHERE `Property` = '" + properties[i] + "'");
  view.Execute();
  var record = view.Fetch();
  if (!record) {
    WScript.Echo('Missing MSI property: ' + properties[i]);
    WScript.Quit(1);
  }
  WScript.Echo(record.StringData(1));
  view.Close();
}
