$registrationSource = @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class SamoyedUserTsf
{
    [ComImport]
    [Guid("71C6E74C-0F28-11D8-A82A-00065B84435C")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ITfInputProcessorProfileMgr
    {
        [PreserveSig] int ActivateProfile(uint type, ushort lang, ref Guid clsid, ref Guid profile, IntPtr hkl, uint flags);
        [PreserveSig] int DeactivateProfile(uint type, ushort lang, ref Guid clsid, ref Guid profile, IntPtr hkl, uint flags);
        [PreserveSig] int GetProfile(uint type, ushort lang, ref Guid clsid, ref Guid profile, IntPtr hkl, IntPtr result);
        [PreserveSig] int EnumProfiles(ushort lang, out IEnumTfInputProcessorProfiles result);
        [PreserveSig] int ReleaseInputProcessor(ref Guid clsid, uint flags);
        [PreserveSig]
        int RegisterProfile(
            ref Guid clsid,
            ushort lang,
            ref Guid profile,
            [MarshalAs(UnmanagedType.LPWStr)] string description,
            uint descriptionLength,
            [MarshalAs(UnmanagedType.LPWStr)] string iconPath,
            uint iconPathLength,
            uint iconIndex,
            IntPtr substituteLayout,
            uint preferredLayout,
            [MarshalAs(UnmanagedType.Bool)] bool enabledByDefault,
            uint flags
        );
        [PreserveSig] int UnregisterProfile(ref Guid clsid, ushort lang, ref Guid profile, uint flags);
        [PreserveSig] int GetActiveProfile(ref Guid category, IntPtr result);
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct TfInputProcessorProfile
    {
        public uint profileType;
        public ushort langId;
        public Guid clsid;
        public Guid profile;
        public Guid category;
        public IntPtr substituteLayout;
        public uint capabilities;
        public IntPtr layout;
        public uint flags;
    }

    [ComImport]
    [Guid("71C6E74D-0F28-11D8-A82A-00065B84435C")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IEnumTfInputProcessorProfiles
    {
        [PreserveSig] int Clone(out IEnumTfInputProcessorProfiles result);
        [PreserveSig] int Next(uint count, out TfInputProcessorProfile profile, out uint fetched);
        [PreserveSig] int Reset();
        [PreserveSig] int Skip(uint count);
    }

    [ComImport]
    [Guid("C3ACEFB5-F69D-4905-938F-FCADCF4BE830")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ITfCategoryMgr
    {
        [PreserveSig]
        int RegisterCategory(ref Guid clsid, ref Guid category, ref Guid item);

        [PreserveSig]
        int UnregisterCategory(ref Guid clsid, ref Guid category, ref Guid item);

        [PreserveSig]
        int EnumCategoriesInItem(ref Guid item, out IEnumGuid categories);
    }

    [ComImport]
    [Guid("0002E000-0000-0000-C000-000000000046")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IEnumGuid
    {
        [PreserveSig] int Next(uint count, out Guid category, out uint fetched);
        [PreserveSig] int Skip(uint count);
        [PreserveSig] int Reset();
        [PreserveSig] int Clone(out IEnumGuid result);
    }

    private static readonly Guid ProfilesClsid = new Guid("33C53A50-F456-4884-B049-85FD643ECFED");
    private static readonly Guid CategoryMgrClsid = new Guid("A4B544A1-438D-4B41-9325-869523E2D6C7");
    private static readonly Guid KeyboardCategory = new Guid("34745C63-B2F0-4784-8B67-5E12C8701A31");
    private static readonly Guid InputModeCompartmentCategory = new Guid("CCF05DD7-4A87-11D7-A6E2-00065B84435C");
    private static readonly Guid SystemTraySupportCategory = new Guid("25504FB4-7BAB-4BC1-9C69-CF81890F0EF5");
    private static readonly Guid ImmersiveSupportCategory = new Guid("13A016DF-560B-46CD-947A-4C3AF1E0E35D");
    private static readonly Guid UiElementEnabledCategory = new Guid("49D2F9CF-1F5E-11D7-A6D3-00065B84435C");
    private static readonly Guid DisplayProviderCategory = new Guid("046B8C80-1647-40F7-9B21-B93B81AABC1B");
    private static readonly Guid DisplayPropertyCategory = new Guid("B95F181B-EA4C-4AF1-8056-7C321ABBB091");
    private const uint ProfileRegistrationFlags = 0;
    private static readonly Guid[] DisplayAttributes = {
        new Guid("E6D97C36-3918-4A57-8BA5-A8C6EBAE0651"),
        new Guid("A4F8D227-D779-4BC2-849A-E1BC13E3DB67"),
        new Guid("F1F8DA8C-5F80-4CF9-9DB8-028F80CB5A92")
    };

    private static T CreateCom<T>(Guid clsid) where T : class
    {
        Type type = Type.GetTypeFromCLSID(clsid, true);
        return (T)Activator.CreateInstance(type);
    }

    private static void Check(int hr, string operation)
    {
        if (hr < 0)
        {
            throw new COMException(
                operation + " failed. HRESULT=0x" + ((uint)hr).ToString("X8"),
                hr
            );
        }
    }

    private static void SetCategory(ITfCategoryMgr manager, Guid clsid, Guid category, Guid item)
    {
        Check(manager.RegisterCategory(ref clsid, ref category, ref item), "RegisterCategory");
    }

    private static bool IsCategoryRegistered(ITfCategoryMgr manager, Guid item, Guid category)
    {
        IEnumGuid categories;
        Check(manager.EnumCategoriesInItem(ref item, out categories), "EnumCategoriesInItem");
        try
        {
            while (true)
            {
                Guid current;
                uint fetched;
                int hr = categories.Next(1, out current, out fetched);
                if (hr == 1 && fetched == 0)
                {
                    return false;
                }
                Check(hr, "EnumCategoriesInItem::Next");
                if (fetched != 1)
                {
                    throw new COMException("EnumCategoriesInItem::Next returned no category.", unchecked((int)0x8000FFFF));
                }
                if (current == category)
                {
                    return true;
                }
            }
        }
        finally
        {
            Marshal.FinalReleaseComObject(categories);
        }
    }

    private static void RemoveCategory(ITfCategoryMgr manager, Guid clsid, Guid category, Guid item)
    {
        if (IsCategoryRegistered(manager, item, category))
        {
            Check(manager.UnregisterCategory(ref clsid, ref category, ref item), "UnregisterCategory");
        }
    }

    private static bool IsProfileRegistered(
        ITfInputProcessorProfileMgr manager,
        Guid clsid,
        Guid profile,
        ushort langId
    )
    {
        IEnumTfInputProcessorProfiles profiles;
        Check(manager.EnumProfiles(langId, out profiles), "EnumProfiles");
        try
        {
            while (true)
            {
                TfInputProcessorProfile current;
                uint fetched;
                int hr = profiles.Next(1, out current, out fetched);
                if (hr == 1 && fetched == 0)
                {
                    return false;
                }
                Check(hr, "EnumProfiles::Next");
                if (fetched != 1)
                {
                    throw new COMException("EnumProfiles::Next returned no profile.", unchecked((int)0x8000FFFF));
                }
                if (current.profileType == 1 &&
                    current.langId == langId &&
                    current.clsid == clsid &&
                    current.profile == profile)
                {
                    return true;
                }
            }
        }
        finally
        {
            Marshal.FinalReleaseComObject(profiles);
        }
    }

    public static void Register(string clsidText, string profileText, ushort langId, string iconPath)
    {
        Guid clsid = new Guid(clsidText);
        Guid profile = new Guid(profileText);
        ITfInputProcessorProfileMgr profileManager = CreateCom<ITfInputProcessorProfileMgr>(ProfilesClsid);
        ITfCategoryMgr categoryManager = CreateCom<ITfCategoryMgr>(CategoryMgrClsid);

        try
        {
            Check(
                profileManager.RegisterProfile(
                    ref clsid,
                    langId,
                    ref profile,
                    "Samoyed IME",
                    (uint)"Samoyed IME".Length,
                    iconPath,
                    (uint)iconPath.Length,
                    0,
                    IntPtr.Zero,
                    0,
                    true,
                    ProfileRegistrationFlags
                ),
                "ITfInputProcessorProfileMgr::RegisterProfile"
            );

            SetCategory(categoryManager, clsid, KeyboardCategory, clsid);
            SetCategory(categoryManager, clsid, InputModeCompartmentCategory, clsid);
            SetCategory(categoryManager, clsid, SystemTraySupportCategory, clsid);
            SetCategory(categoryManager, clsid, ImmersiveSupportCategory, clsid);
            SetCategory(categoryManager, clsid, UiElementEnabledCategory, clsid);
            SetCategory(categoryManager, clsid, DisplayProviderCategory, clsid);
            foreach (Guid attribute in DisplayAttributes)
            {
                SetCategory(categoryManager, clsid, DisplayPropertyCategory, attribute);
            }

        }
        finally
        {
            Marshal.FinalReleaseComObject(categoryManager);
            Marshal.FinalReleaseComObject(profileManager);
        }
    }

    public static bool ActivateFallbackProfile(string clsidText, string profileText, ushort langId)
    {
        Guid ownClsid = new Guid(clsidText);
        Guid ownProfile = new Guid(profileText);
        Guid[] preferredClsids = {
            new Guid("D5A86FD5-5308-47EA-AD16-9C4EB160EC3C"),
            new Guid("E7EA138E-69F8-11D5-A3C7-00C04F79E5E3")
        };
        ITfInputProcessorProfileMgr profileManager = CreateCom<ITfInputProcessorProfileMgr>(ProfilesClsid);

        try
        {
            List<TfInputProcessorProfile> preferred = new List<TfInputProcessorProfile>();
            List<TfInputProcessorProfile> others = new List<TfInputProcessorProfile>();
            bool foundOwn = false;
            uint ownProfileType = 0;

            IEnumTfInputProcessorProfiles profiles;
            Check(profileManager.EnumProfiles(langId, out profiles), "EnumProfiles");

            try
            {
                while (true)
                {
                    TfInputProcessorProfile current;
                    uint fetched;
                    int hr = profiles.Next(1, out current, out fetched);
                    if (hr == 1 && fetched == 0)
                    {
                        break;
                    }
                    Check(hr, "EnumProfiles::Next");
                    if (fetched != 1)
                    {
                        throw new COMException("EnumProfiles::Next returned no profile.", unchecked((int)0x8000FFFF));
                    }

                    if (current.clsid == ownClsid && current.profile == ownProfile)
                    {
                        foundOwn = true;
                        ownProfileType = current.profileType;
                        continue;
                    }

                    bool isPreferred = false;
                    foreach (Guid preferredClsid in preferredClsids)
                    {
                        if (current.clsid == preferredClsid)
                        {
                            isPreferred = true;
                            break;
                        }
                    }

                    if (isPreferred)
                    {
                        preferred.Add(current);
                    }
                    else
                    {
                        others.Add(current);
                    }
                }
            }
            finally
            {
                Marshal.FinalReleaseComObject(profiles);
            }

            if (foundOwn)
            {
                profileManager.DeactivateProfile(
                    ownProfileType,
                    langId,
                    ref ownClsid,
                    ref ownProfile,
                    IntPtr.Zero,
                    0
                );
            }

            foreach (TfInputProcessorProfile candidate in preferred)
            {
                Guid candidateClsid = candidate.clsid;
                Guid candidateProfile = candidate.profile;
                int hr = profileManager.ActivateProfile(
                    candidate.profileType,
                    langId,
                    ref candidateClsid,
                    ref candidateProfile,
                    IntPtr.Zero,
                    0
                );
                if (hr >= 0)
                {
                    return true;
                }
            }

            foreach (TfInputProcessorProfile candidate in others)
            {
                Guid candidateClsid = candidate.clsid;
                Guid candidateProfile = candidate.profile;
                int hr = profileManager.ActivateProfile(
                    candidate.profileType,
                    langId,
                    ref candidateClsid,
                    ref candidateProfile,
                    IntPtr.Zero,
                    0
                );
                if (hr >= 0)
                {
                    return true;
                }
            }

            return false;
        }
        finally
        {
            Marshal.FinalReleaseComObject(profileManager);
        }
    }

    public static void Unregister(string clsidText, string profileText, ushort langId)
    {
        Guid clsid = new Guid(clsidText);
        Guid profile = new Guid(profileText);
        ITfInputProcessorProfileMgr profileManager = CreateCom<ITfInputProcessorProfileMgr>(ProfilesClsid);
        ITfCategoryMgr categoryManager = CreateCom<ITfCategoryMgr>(CategoryMgrClsid);

        try
        {
            if (IsProfileRegistered(profileManager, clsid, profile, langId))
            {
                Check(
                    profileManager.UnregisterProfile(
                        ref clsid,
                        langId,
                        ref profile,
                        ProfileRegistrationFlags
                    ),
                    "ITfInputProcessorProfileMgr::UnregisterProfile"
                );
            }

            foreach (Guid attribute in DisplayAttributes)
            {
                RemoveCategory(categoryManager, clsid, DisplayPropertyCategory, attribute);
            }
            RemoveCategory(categoryManager, clsid, DisplayProviderCategory, clsid);
            RemoveCategory(categoryManager, clsid, UiElementEnabledCategory, clsid);
            RemoveCategory(categoryManager, clsid, ImmersiveSupportCategory, clsid);
            RemoveCategory(categoryManager, clsid, SystemTraySupportCategory, clsid);
            RemoveCategory(categoryManager, clsid, InputModeCompartmentCategory, clsid);
            RemoveCategory(categoryManager, clsid, KeyboardCategory, clsid);
        }
        finally
        {
            Marshal.FinalReleaseComObject(categoryManager);
            Marshal.FinalReleaseComObject(profileManager);
        }
    }

}
"@

if (-not ("SamoyedUserTsf" -as [type])) {
    Add-Type -TypeDefinition $registrationSource
}
